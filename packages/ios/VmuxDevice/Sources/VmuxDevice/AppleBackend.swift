import Foundation

#if canImport(LocalAuthentication)
import LocalAuthentication
#endif

#if canImport(AVFoundation)
import AVFoundation
#endif

#if canImport(Photos)
import Photos
#endif

#if canImport(CoreLocation)
import CoreLocation
#endif

#if canImport(Network)
import Network
#endif

#if canImport(UserNotifications)
import UserNotifications
#endif

#if canImport(UIKit)
import UIKit
#endif

#if canImport(WebKit)
import WebKit
#endif

#if canImport(LocalAuthentication)
public enum AppleBiometricInspector {
    public static func currentAvailability() -> BiometricAvailability {
        let biometricContext = LAContext()
        var biometricError: NSError?
        let biometricReady = biometricContext.canEvaluatePolicy(
            .deviceOwnerAuthenticationWithBiometrics,
            error: &biometricError
        )

        let credentialContext = LAContext()
        var credentialError: NSError?
        let deviceCredentialAvailable = credentialContext.canEvaluatePolicy(
            .deviceOwnerAuthentication,
            error: &credentialError
        )

        let kind: BiometricKind
        switch biometricContext.biometryType {
        case .faceID:
            kind = .faceId
        case .touchID:
            kind = .touchId
        default:
            kind = deviceCredentialAvailable ? .deviceCredential : .none
        }

        return BiometricAvailability(
            kind: kind,
            enrolled: biometricReady,
            deviceCredentialAvailable: deviceCredentialAvailable
        )
    }
}
#endif

#if canImport(AVFoundation) && os(iOS)
public extension BarcodeFormat {
    var avMetadataObjectType: AVMetadataObject.ObjectType {
        switch self {
        case .qr:
            return .qr
        case .ean13:
            return .ean13
        case .code128:
            return .code128
        case .pdf417:
            return .pdf417
        }
    }

    init?(avMetadataObjectType: AVMetadataObject.ObjectType) {
        switch avMetadataObjectType {
        case .qr:
            self = .qr
        case .ean13:
            self = .ean13
        case .code128:
            self = .code128
        case .pdf417:
            self = .pdf417
        default:
            return nil
        }
    }
}
#endif

#if canImport(Network)
public final class AppleNetworkReachabilityMonitor: @unchecked Sendable {
    private let queue: DispatchQueue
    private let lock = NSLock()
    private var monitor: NWPathMonitor?

    public init(queue: DispatchQueue = DispatchQueue(label: "ai.vmux.device.network")) {
        self.queue = queue
    }

    public static func reachability(from path: NWPath) -> NetworkReachability {
        guard path.status == .satisfied else {
            return .offline
        }
        if path.usesInterfaceType(.wifi) {
            return .wifi
        }
        if path.usesInterfaceType(.cellular) {
            return .cellular
        }
        if path.usesInterfaceType(.wiredEthernet) {
            return .ethernet
        }
        return .unknown
    }

    public func start(onChange: @escaping @Sendable (NetworkReachability) -> Void) {
        stop()
        let pathMonitor = NWPathMonitor()
        pathMonitor.pathUpdateHandler = { path in
            onChange(Self.reachability(from: path))
        }
        lock.lock()
        monitor = pathMonitor
        lock.unlock()
        pathMonitor.start(queue: queue)
    }

    public func start(emittingTo bridge: VmuxDeviceBridge) {
        start { [weak bridge] reachability in
            _ = try? bridge?.networkReachabilityChanged(reachability)
        }
    }

    public func stop() {
        lock.lock()
        let current = monitor
        monitor = nil
        lock.unlock()
        current?.cancel()
    }

    deinit {
        stop()
    }
}
#endif

#if canImport(CoreLocation)
private final class AppleLocationPermissionRequester: NSObject, CLLocationManagerDelegate,
    @unchecked Sendable
{
    private let lock = NSLock()
    private var manager: CLLocationManager?
    private var pendingCompletions: [@Sendable (PermissionStatus) -> Void] = []

    static func mapAuthorizationStatus(_ status: CLAuthorizationStatus) -> PermissionStatus {
        switch status {
        case .authorizedAlways:
            return .granted
        #if os(iOS) || os(tvOS) || os(watchOS) || os(visionOS)
        case .authorizedWhenInUse:
            return .granted
        #endif
        case .denied:
            return .denied
        case .restricted:
            return .restricted
        case .notDetermined:
            return .unknown
        @unknown default:
            return .unknown
        }
    }

    func request(completion: @escaping @Sendable (PermissionStatus) -> Void) {
        DispatchQueue.main.async { [weak self] in
            guard let self else {
                completion(.unknown)
                return
            }
            let locationManager: CLLocationManager
            self.lock.lock()
            if let existing = self.manager {
                locationManager = existing
            } else {
                let created = CLLocationManager()
                created.delegate = self
                self.manager = created
                locationManager = created
            }
            let currentStatus = locationManager.authorizationStatus
            if currentStatus != .notDetermined {
                self.lock.unlock()
                completion(Self.mapAuthorizationStatus(currentStatus))
                return
            }
            self.pendingCompletions.append(completion)
            self.lock.unlock()

            #if os(iOS) || os(tvOS) || os(watchOS) || os(visionOS)
            locationManager.requestWhenInUseAuthorization()
            #else
            locationManager.requestAlwaysAuthorization()
            #endif
        }
    }

    func locationManagerDidChangeAuthorization(_ manager: CLLocationManager) {
        let currentStatus = manager.authorizationStatus
        guard currentStatus != .notDetermined else { return }
        let mapped = Self.mapAuthorizationStatus(currentStatus)
        lock.lock()
        let completions = pendingCompletions
        pendingCompletions.removeAll()
        lock.unlock()
        for completion in completions {
            completion(mapped)
        }
    }
}
#endif

#if canImport(UIKit)
public final class AppleVmuxDeviceBackend: VmuxDeviceBackend, @unchecked Sendable {
    public typealias PresenterProvider = @MainActor () -> UIViewController?
    public typealias BarcodeScannerHandler =
        ([BarcodeFormat], @escaping @Sendable (BarcodeScanResult) -> Void) -> Void
    public typealias SystemBarsHandler = @Sendable (SystemBarsStyle, Bool) -> Void
    public typealias OrientationHandler = @Sendable (ScreenOrientation) -> Void

    private let presenterProvider: PresenterProvider
    private let barcodeScanner: BarcodeScannerHandler?
    private let systemBarsHandler: SystemBarsHandler?
    private let orientationHandler: OrientationHandler?
    private let lock = NSLock()
    private var pendingPushCompletions: [@Sendable (String?) -> Void] = []
    private var storedSystemBarsStyle: SystemBarsStyle = .auto
    private var storedSystemBarsTranslucent: Bool = false
    private var storedOrientation: ScreenOrientation = .auto
    #if canImport(CoreLocation)
    private let locationRequester = AppleLocationPermissionRequester()
    #endif

    public init(
        presenterProvider: @escaping PresenterProvider,
        barcodeScanner: BarcodeScannerHandler? = nil,
        systemBarsHandler: SystemBarsHandler? = nil,
        orientationHandler: OrientationHandler? = nil
    ) {
        self.presenterProvider = presenterProvider
        self.barcodeScanner = barcodeScanner
        self.systemBarsHandler = systemBarsHandler
        self.orientationHandler = orientationHandler
    }

    public var currentSystemBarsStyle: SystemBarsStyle {
        lock.lock()
        defer { lock.unlock() }
        return storedSystemBarsStyle
    }

    public var currentSystemBarsTranslucent: Bool {
        lock.lock()
        defer { lock.unlock() }
        return storedSystemBarsTranslucent
    }

    public var currentOrientation: ScreenOrientation {
        lock.lock()
        defer { lock.unlock() }
        return storedOrientation
    }

    public var preferredStatusBarStyle: UIStatusBarStyle {
        switch currentSystemBarsStyle {
        case .auto:
            return .default
        case .light:
            return .darkContent
        case .dark:
            return .lightContent
        }
    }

    public var supportedInterfaceOrientations: UIInterfaceOrientationMask {
        Self.interfaceOrientationMask(for: currentOrientation)
    }

    public static func interfaceOrientationMask(
        for orientation: ScreenOrientation
    ) -> UIInterfaceOrientationMask {
        switch orientation {
        case .auto:
            return .all
        case .portrait:
            return .portrait
        case .landscape:
            return .landscape
        }
    }

    public static func lifecycleState(from appState: UIApplication.State) -> AppLifecycleState {
        switch appState {
        case .active:
            return .foreground
        case .inactive:
            return .inactive
        case .background:
            return .background
        @unknown default:
            return .inactive
        }
    }

    public static func keyboardMetrics(
        from notification: Notification,
        visible: Bool
    ) -> SoftKeyboardMetrics {
        let userInfo = notification.userInfo
        let frame = (userInfo?[UIResponder.keyboardFrameEndUserInfoKey] as? NSValue)?.cgRectValue
        let height: Float = visible ? Float(max(0, frame?.height ?? 0)) : 0
        let durationSeconds =
            (userInfo?[UIResponder.keyboardAnimationDurationUserInfoKey] as? NSNumber)?.doubleValue
            ?? 0
        let durationMs = UInt32(max(0, (durationSeconds * 1000.0).rounded()))
        return SoftKeyboardMetrics(
            visible: visible,
            height: height,
            animationDurationMs: durationMs
        )
    }

    @MainActor
    public static func safeAreaInsets(for view: UIView) -> SafeAreaInsets {
        let insets = view.safeAreaInsets
        return SafeAreaInsets(
            top: Float(insets.top),
            right: Float(insets.right),
            bottom: Float(insets.bottom),
            left: Float(insets.left)
        )
    }

    public static func hexToken(from deviceToken: Data) -> String {
        deviceToken.map { String(format: "%02x", $0) }.joined()
    }

    public func triggerHaptic(style: HapticStyle) {
        DispatchQueue.main.async {
            switch style {
            case .light:
                let generator = UIImpactFeedbackGenerator(style: .light)
                generator.prepare()
                generator.impactOccurred()
            case .medium:
                let generator = UIImpactFeedbackGenerator(style: .medium)
                generator.prepare()
                generator.impactOccurred()
            case .heavy:
                let generator = UIImpactFeedbackGenerator(style: .heavy)
                generator.prepare()
                generator.impactOccurred()
            case .selection:
                let generator = UISelectionFeedbackGenerator()
                generator.prepare()
                generator.selectionChanged()
            case .success:
                let generator = UINotificationFeedbackGenerator()
                generator.prepare()
                generator.notificationOccurred(.success)
            case .warning:
                let generator = UINotificationFeedbackGenerator()
                generator.prepare()
                generator.notificationOccurred(.warning)
            case .error:
                let generator = UINotificationFeedbackGenerator()
                generator.prepare()
                generator.notificationOccurred(.error)
            }
        }
    }

    public func requestBiometricAuth(
        requestId: UInt64,
        reason: String,
        allowDeviceCredential: Bool,
        completion: @escaping @Sendable (BiometricAuthResult) -> Void
    ) {
        #if canImport(LocalAuthentication)
        let context = LAContext()
        let policy: LAPolicy =
            allowDeviceCredential
            ? .deviceOwnerAuthentication
            : .deviceOwnerAuthenticationWithBiometrics

        var authError: NSError?
        guard context.canEvaluatePolicy(policy, error: &authError) else {
            completion(
                BiometricAuthResult(
                    authenticated: false,
                    error: authError?.localizedDescription ?? "biometric authentication unavailable"
                )
            )
            return
        }

        context.evaluatePolicy(policy, localizedReason: reason) { success, error in
            if success {
                completion(BiometricAuthResult(authenticated: true, error: nil))
            } else {
                completion(
                    BiometricAuthResult(
                        authenticated: false,
                        error: error?.localizedDescription ?? "biometric authentication failed"
                    )
                )
            }
        }
        #else
        completion(
            BiometricAuthResult(
                authenticated: false,
                error: "LocalAuthentication unavailable on this platform"
            )
        )
        #endif
    }

    public func shareContent(
        requestId: UInt64,
        title: String?,
        text: String?,
        url: String?,
        completion: @escaping @Sendable (ShareContentResult) -> Void
    ) {
        var items: [Any] = []
        if let title, !title.isEmpty {
            items.append(title)
        }
        if let text, !text.isEmpty {
            items.append(text)
        }
        if let urlString = url, !urlString.isEmpty {
            if let parsed = URL(string: urlString) {
                items.append(parsed)
            } else {
                items.append(urlString)
            }
        }

        guard !items.isEmpty else {
            completion(
                ShareContentResult(
                    completed: false,
                    error: "share request requires at least one of title, text, or url"
                )
            )
            return
        }

        DispatchQueue.main.async {
            guard let presenter = self.presenterProvider() else {
                completion(
                    ShareContentResult(
                        completed: false,
                        error: "no presenting view controller available for share sheet"
                    )
                )
                return
            }

            let controller = UIActivityViewController(activityItems: items, applicationActivities: nil)
            controller.completionWithItemsHandler = { _, completed, _, error in
                completion(
                    ShareContentResult(
                        completed: completed,
                        error: error?.localizedDescription
                    )
                )
            }
            if let popover = controller.popoverPresentationController {
                popover.sourceView = presenter.view
                popover.sourceRect = CGRect(
                    x: presenter.view.bounds.midX,
                    y: presenter.view.bounds.midY,
                    width: 1,
                    height: 1
                )
            }
            presenter.present(controller, animated: true)
        }
    }

    public func scanBarcode(
        requestId: UInt64,
        formats: [BarcodeFormat],
        completion: @escaping @Sendable (BarcodeScanResult) -> Void
    ) {
        guard let scanner = barcodeScanner else {
            completion(
                BarcodeScanResult(
                    value: nil,
                    format: nil,
                    cancelled: false,
                    error: "no barcode scanner configured on AppleVmuxDeviceBackend"
                )
            )
            return
        }
        scanner(formats, completion)
    }

    public func registerPush(completion: @escaping @Sendable (String?) -> Void) {
        #if canImport(UserNotifications)
        lock.lock()
        pendingPushCompletions.append(completion)
        lock.unlock()

        UNUserNotificationCenter.current().requestAuthorization(
            options: [.alert, .badge, .sound]
        ) { [weak self] granted, _ in
            guard let self else { return }
            if granted {
                DispatchQueue.main.async {
                    UIApplication.shared.registerForRemoteNotifications()
                }
            } else {
                self.completePendingPushRegistrations(with: nil)
            }
        }
        #else
        completion(nil)
        #endif
    }

    public func deliverDeviceToken(_ deviceToken: Data) {
        completePendingPushRegistrations(with: Self.hexToken(from: deviceToken))
    }

    public func failPushRegistration() {
        completePendingPushRegistrations(with: nil)
    }

    public func requestPermission(
        requestId: UInt64,
        kind: PermissionKind,
        completion: @escaping @Sendable (PermissionStatus) -> Void
    ) {
        switch kind {
        case .camera:
            #if canImport(AVFoundation)
            requestAVPermission(mediaType: .video, completion: completion)
            #else
            completion(.unknown)
            #endif
        case .microphone:
            #if canImport(AVFoundation)
            requestAVPermission(mediaType: .audio, completion: completion)
            #else
            completion(.unknown)
            #endif
        case .photos:
            #if canImport(Photos)
            let status = PHPhotoLibrary.authorizationStatus(for: .readWrite)
            if status == .notDetermined {
                PHPhotoLibrary.requestAuthorization(for: .readWrite) { updated in
                    completion(Self.mapPhotoStatus(updated))
                }
            } else {
                completion(Self.mapPhotoStatus(status))
            }
            #else
            completion(.unknown)
            #endif
        case .notifications:
            #if canImport(UserNotifications)
            UNUserNotificationCenter.current().requestAuthorization(
                options: [.alert, .badge, .sound]
            ) { granted, _ in
                if granted {
                    completion(.granted)
                } else {
                    UNUserNotificationCenter.current().getNotificationSettings { settings in
                        completion(Self.mapNotificationStatus(settings.authorizationStatus))
                    }
                }
            }
            #else
            completion(.unknown)
            #endif
        case .location:
            #if canImport(CoreLocation)
            locationRequester.request(completion: completion)
            #else
            completion(.unknown)
            #endif
        }
    }

    public func openAppSettings(requestId: UInt64) {
        DispatchQueue.main.async {
            guard let url = URL(string: UIApplication.openSettingsURLString) else {
                return
            }
            UIApplication.shared.open(url, options: [:], completionHandler: nil)
        }
    }

    public func updateSystemBars(style: SystemBarsStyle, translucent: Bool) {
        lock.lock()
        storedSystemBarsStyle = style
        storedSystemBarsTranslucent = translucent
        lock.unlock()

        systemBarsHandler?(style, translucent)

        DispatchQueue.main.async {
            self.presenterProvider()?.setNeedsStatusBarAppearanceUpdate()
        }
    }

    public func lockOrientation(orientation: ScreenOrientation) {
        lock.lock()
        storedOrientation = orientation
        lock.unlock()

        orientationHandler?(orientation)

        let mask = Self.interfaceOrientationMask(for: orientation)
        DispatchQueue.main.async {
            if #available(iOS 16.0, *) {
                if let presenter = self.presenterProvider() {
                    presenter.setNeedsUpdateOfSupportedInterfaceOrientations()
                    if let windowScene = presenter.viewIfLoaded?.window?.windowScene {
                        windowScene.requestGeometryUpdate(
                            .iOS(interfaceOrientations: mask),
                            errorHandler: nil
                        )
                    }
                }
            } else {
                UIViewController.attemptRotationToDeviceOrientation()
            }
        }
    }

    public func setKeepAwake(enabled: Bool) {
        DispatchQueue.main.async {
            UIApplication.shared.isIdleTimerDisabled = enabled
        }
    }

    #if canImport(AVFoundation)
    private func requestAVPermission(
        mediaType: AVMediaType,
        completion: @escaping @Sendable (PermissionStatus) -> Void
    ) {
        switch AVCaptureDevice.authorizationStatus(for: mediaType) {
        case .authorized:
            completion(.granted)
        case .denied:
            completion(.denied)
        case .restricted:
            completion(.restricted)
        case .notDetermined:
            AVCaptureDevice.requestAccess(for: mediaType) { granted in
                completion(granted ? .granted : .denied)
            }
        @unknown default:
            completion(.unknown)
        }
    }
    #endif

    #if canImport(Photos)
    private static func mapPhotoStatus(_ status: PHAuthorizationStatus) -> PermissionStatus {
        switch status {
        case .authorized, .limited:
            return .granted
        case .denied:
            return .denied
        case .restricted:
            return .restricted
        case .notDetermined:
            return .unknown
        @unknown default:
            return .unknown
        }
    }
    #endif

    #if canImport(UserNotifications)
    private static func mapNotificationStatus(
        _ status: UNAuthorizationStatus
    ) -> PermissionStatus {
        switch status {
        case .authorized, .provisional, .ephemeral:
            return .granted
        case .denied:
            return .denied
        case .notDetermined:
            return .unknown
        @unknown default:
            return .unknown
        }
    }
    #endif

    private func completePendingPushRegistrations(with token: String?) {
        lock.lock()
        let completions = pendingPushCompletions
        pendingPushCompletions.removeAll()
        lock.unlock()
        for completion in completions {
            completion(token)
        }
    }
}

public final class AppleDeviceEventObserver: @unchecked Sendable {
    private let bridge: VmuxDeviceBridge
    private let notificationCenter: NotificationCenter
    private let lock = NSLock()
    private var tokens: [NSObjectProtocol] = []
    #if canImport(Network)
    private let networkMonitor = AppleNetworkReachabilityMonitor()
    #endif

    public init(
        bridge: VmuxDeviceBridge,
        notificationCenter: NotificationCenter = .default
    ) {
        self.bridge = bridge
        self.notificationCenter = notificationCenter
    }

    public func start() {
        stop()
        let bridge = self.bridge
        let newTokens: [NSObjectProtocol] = [
            notificationCenter.addObserver(
                forName: UIResponder.keyboardWillShowNotification,
                object: nil,
                queue: .main
            ) { notification in
                let metrics = AppleVmuxDeviceBackend.keyboardMetrics(
                    from: notification,
                    visible: true
                )
                _ = try? bridge.keyboardMetricsChanged(metrics)
            },
            notificationCenter.addObserver(
                forName: UIResponder.keyboardWillHideNotification,
                object: nil,
                queue: .main
            ) { notification in
                let metrics = AppleVmuxDeviceBackend.keyboardMetrics(
                    from: notification,
                    visible: false
                )
                _ = try? bridge.keyboardMetricsChanged(metrics)
            },
            notificationCenter.addObserver(
                forName: UIApplication.didBecomeActiveNotification,
                object: nil,
                queue: .main
            ) { _ in
                _ = try? bridge.appLifecycleChanged(.foreground)
            },
            notificationCenter.addObserver(
                forName: UIApplication.willResignActiveNotification,
                object: nil,
                queue: .main
            ) { _ in
                _ = try? bridge.appLifecycleChanged(.inactive)
            },
            notificationCenter.addObserver(
                forName: UIApplication.didEnterBackgroundNotification,
                object: nil,
                queue: .main
            ) { _ in
                _ = try? bridge.appLifecycleChanged(.background)
            },
        ]

        lock.lock()
        tokens = newTokens
        lock.unlock()

        #if canImport(Network)
        networkMonitor.start(emittingTo: bridge)
        #endif
    }

    public func stop() {
        lock.lock()
        let current = tokens
        tokens.removeAll()
        lock.unlock()
        for token in current {
            notificationCenter.removeObserver(token)
        }
        #if canImport(Network)
        networkMonitor.stop()
        #endif
    }

    deinit {
        stop()
    }
}
#endif

#if canImport(WebKit)
public final class VmuxWebViewBridge: NSObject, WKScriptMessageHandler {
    public nonisolated static let defaultMessageHandlerName = "vmuxDevice"
    public nonisolated static let defaultJSReceiver = "window.__vmuxDeviceReceive"
    public nonisolated static let defaultJSSender = "window.__vmuxDeviceSend"

    public let bridge: VmuxDeviceBridge
    public nonisolated let messageHandlerName: String
    public nonisolated let jsReceiver: String
    public var onDecodeError: ((Error) -> Void)?

    private weak var webView: WKWebView?

    public init(
        bridge: VmuxDeviceBridge,
        messageHandlerName: String = VmuxWebViewBridge.defaultMessageHandlerName,
        jsReceiver: String = VmuxWebViewBridge.defaultJSReceiver
    ) {
        self.bridge = bridge
        self.messageHandlerName = messageHandlerName
        self.jsReceiver = jsReceiver
        super.init()

        let receiver = jsReceiver
        bridge.onNativeEventJSON = { [weak self] eventJSON in
            let script = Self.javascriptDispatchExpression(
                receiver: receiver,
                eventJSON: eventJSON
            )
            DispatchQueue.main.async {
                MainActor.assumeIsolated {
                    self?.webView?.evaluateJavaScript(script, completionHandler: nil)
                }
            }
        }
    }

    public nonisolated static func bootstrapScriptSource(
        messageHandlerName: String = defaultMessageHandlerName,
        jsSender: String = defaultJSSender
    ) -> String {
        let escapedHandler = encodeJSStringLiteral(messageHandlerName)
        return """
        (function() {
          \(jsSender) = function(payload) {
            var json = typeof payload === "string" ? payload : JSON.stringify(payload);
            var handlers = window.webkit && window.webkit.messageHandlers;
            if (handlers && handlers[\(escapedHandler)]) {
              handlers[\(escapedHandler)].postMessage(json);
            }
          };
        })();
        """
    }

    public static func bootstrapUserScript(
        messageHandlerName: String = defaultMessageHandlerName,
        jsSender: String = defaultJSSender
    ) -> WKUserScript {
        WKUserScript(
            source: bootstrapScriptSource(
                messageHandlerName: messageHandlerName,
                jsSender: jsSender
            ),
            injectionTime: .atDocumentStart,
            forMainFrameOnly: true
        )
    }

    public nonisolated static func javascriptDispatchExpression(
        receiver: String = defaultJSReceiver,
        eventJSON: String
    ) -> String {
        let literal = encodeJSStringLiteral(eventJSON)
        return "if (typeof \(receiver) === \"function\") { \(receiver)(\(literal)); }"
    }

    public nonisolated static func encodeJSStringLiteral(_ value: String) -> String {
        var result = "\""
        result.reserveCapacity(value.utf8.count + 2)
        for scalar in value.unicodeScalars {
            switch scalar.value {
            case 0x22:
                result.append("\\\"")
            case 0x5C:
                result.append("\\\\")
            case 0x08:
                result.append("\\b")
            case 0x0C:
                result.append("\\f")
            case 0x0A:
                result.append("\\n")
            case 0x0D:
                result.append("\\r")
            case 0x09:
                result.append("\\t")
            case 0x2028:
                result.append("\\u2028")
            case 0x2029:
                result.append("\\u2029")
            case 0x00...0x1F:
                result.append(String(format: "\\u%04x", scalar.value))
            default:
                result.unicodeScalars.append(scalar)
            }
        }
        result.append("\"")
        return result
    }

    @MainActor
    public func attach(to webView: WKWebView) {
        self.webView = webView
        let controller = webView.configuration.userContentController
        controller.removeScriptMessageHandler(forName: messageHandlerName)
        controller.add(self, name: messageHandlerName)
        controller.addUserScript(
            Self.bootstrapUserScript(messageHandlerName: messageHandlerName)
        )
    }

    @MainActor
    public func detach(from webView: WKWebView) {
        webView.configuration.userContentController.removeScriptMessageHandler(
            forName: messageHandlerName
        )
        if self.webView === webView {
            self.webView = nil
        }
    }

    public func userContentController(
        _ userContentController: WKUserContentController,
        didReceive message: WKScriptMessage
    ) {
        guard message.name == messageHandlerName else { return }
        guard let json = message.body as? String else {
            onDecodeError?(
                BridgeWireError.invalidJson("expected String payload from WKScriptMessage")
            )
            return
        }
        do {
            try bridge.handleHostMessage(json: json)
        } catch {
            onDecodeError?(error)
        }
    }
}
#endif
