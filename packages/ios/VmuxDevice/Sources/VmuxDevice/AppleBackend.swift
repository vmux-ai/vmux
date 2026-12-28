import Foundation

#if canImport(LocalAuthentication)
import LocalAuthentication
#endif

#if canImport(AVFoundation)
import AVFoundation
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

#if canImport(UIKit)
public final class AppleVmuxDeviceBackend: VmuxDeviceBackend, @unchecked Sendable {
    public typealias PresenterProvider = @MainActor () -> UIViewController?
    public typealias BarcodeScannerHandler =
        ([BarcodeFormat], @escaping @Sendable (BarcodeScanResult) -> Void) -> Void

    private let presenterProvider: PresenterProvider
    private let barcodeScanner: BarcodeScannerHandler?
    private let lock = NSLock()
    private var pendingPushCompletions: [@Sendable (String?) -> Void] = []

    public init(
        presenterProvider: @escaping PresenterProvider,
        barcodeScanner: BarcodeScannerHandler? = nil
    ) {
        self.presenterProvider = presenterProvider
        self.barcodeScanner = barcodeScanner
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
