import Foundation

public final class VmuxDeviceBridge: @unchecked Sendable {
    public let backend: VmuxDeviceBackend
    private let lock = NSLock()
    private var nativeEventHandler: ((String) -> Void)?

    public var onNativeEventJSON: ((String) -> Void)? {
        get {
            lock.lock()
            defer { lock.unlock() }
            return nativeEventHandler
        }
        set {
            lock.lock()
            nativeEventHandler = newValue
            lock.unlock()
        }
    }

    public init(
        backend: VmuxDeviceBackend,
        onNativeEventJSON: ((String) -> Void)? = nil
    ) {
        self.backend = backend
        self.nativeEventHandler = onNativeEventJSON
    }

    public func handleHostMessage(json: String) throws {
        let envelope = try BridgeHostEnvelope.decode(from: json)
        handle(command: envelope.command)
    }

    public func handleHostMessage(data: Data) throws {
        let envelope = try BridgeHostEnvelope.decode(from: data)
        handle(command: envelope.command)
    }

    public func handle(command: BridgeHostCommand) {
        switch command {
        case .triggerHaptic(let style):
            backend.triggerHaptic(style: style)

        case .requestBiometricAuth(let requestId, let reason, let allowDeviceCredential):
            backend.requestBiometricAuth(
                requestId: requestId,
                reason: reason,
                allowDeviceCredential: allowDeviceCredential
            ) { [weak self] result in
                _ = try? self?.emit(
                    event: .biometricAuthCompleted(
                        requestId: requestId,
                        authenticated: result.authenticated,
                        error: result.error
                    )
                )
            }

        case .shareContent(let requestId, let title, let text, let url):
            backend.shareContent(
                requestId: requestId,
                title: title,
                text: text,
                url: url
            ) { [weak self] result in
                _ = try? self?.emit(
                    event: .shareContentCompleted(
                        requestId: requestId,
                        completed: result.completed,
                        error: result.error
                    )
                )
            }

        case .scanBarcode(let requestId, let formats):
            backend.scanBarcode(requestId: requestId, formats: formats) { [weak self] result in
                _ = try? self?.emit(
                    event: .barcodeScanCompleted(
                        requestId: requestId,
                        value: result.value,
                        format: result.format,
                        cancelled: result.cancelled,
                        error: result.error
                    )
                )
            }

        case .registerPush:
            backend.registerPush { [weak self] token in
                guard let token, !token.isEmpty else { return }
                _ = try? self?.emit(event: .pushTokenReceived(token: token))
            }

        case .requestPermission(let requestId, let kind):
            backend.requestPermission(requestId: requestId, kind: kind) { [weak self] status in
                _ = try? self?.emit(
                    event: .permissionStatusChanged(
                        requestId: requestId,
                        kind: kind,
                        status: status
                    )
                )
            }

        case .openAppSettings(let requestId):
            backend.openAppSettings(requestId: requestId)

        case .updateSystemBars(let style, let translucent):
            backend.updateSystemBars(style: style, translucent: translucent)

        case .lockOrientation(let orientation):
            backend.lockOrientation(orientation: orientation)

        case .setKeepAwake(let enabled):
            backend.setKeepAwake(enabled: enabled)
        }
    }

    @discardableResult
    public func emit(event: BridgeNativeEvent) throws -> String {
        let json = try BridgeNativeEnvelope(event: event).encodeJSON()
        let handler = onNativeEventJSON
        handler?(json)
        return json
    }

    @discardableResult
    public func safeAreaUpdated(top: Float, right: Float, bottom: Float, left: Float) throws -> String {
        try emit(
            event: .safeAreaInsetsUpdated(top: top, right: right, bottom: bottom, left: left)
        )
    }

    @discardableResult
    public func safeAreaUpdated(_ insets: SafeAreaInsets) throws -> String {
        try safeAreaUpdated(
            top: insets.top,
            right: insets.right,
            bottom: insets.bottom,
            left: insets.left
        )
    }

    @discardableResult
    public func biometricAvailabilityUpdated(
        kind: BiometricKind,
        enrolled: Bool,
        deviceCredentialAvailable: Bool
    ) throws -> String {
        try emit(
            event: .biometricAvailabilityUpdated(
                kind: kind,
                enrolled: enrolled,
                deviceCredentialAvailable: deviceCredentialAvailable
            )
        )
    }

    @discardableResult
    public func biometricAvailabilityUpdated(_ availability: BiometricAvailability) throws -> String {
        try biometricAvailabilityUpdated(
            kind: availability.kind,
            enrolled: availability.enrolled,
            deviceCredentialAvailable: availability.deviceCredentialAvailable
        )
    }

    @discardableResult
    public func pushTokenReceived(_ token: String) throws -> String {
        try emit(event: .pushTokenReceived(token: token))
    }

    @discardableResult
    public func pushMessageReceived(
        title: String?,
        body: String?,
        payloadJson: String
    ) throws -> String {
        try emit(
            event: .pushMessageReceived(
                title: title,
                body: body,
                payloadJson: payloadJson
            )
        )
    }

    @discardableResult
    public func permissionStatusChanged(
        requestId: UInt64? = nil,
        kind: PermissionKind,
        status: PermissionStatus
    ) throws -> String {
        try emit(
            event: .permissionStatusChanged(
                requestId: requestId,
                kind: kind,
                status: status
            )
        )
    }

    @discardableResult
    public func keyboardMetricsChanged(
        visible: Bool,
        height: Float,
        animationDurationMs: UInt32
    ) throws -> String {
        try emit(
            event: .keyboardMetricsChanged(
                visible: visible,
                height: height,
                animationDurationMs: animationDurationMs
            )
        )
    }

    @discardableResult
    public func keyboardMetricsChanged(_ metrics: SoftKeyboardMetrics) throws -> String {
        try keyboardMetricsChanged(
            visible: metrics.visible,
            height: metrics.height,
            animationDurationMs: metrics.animationDurationMs
        )
    }

    @discardableResult
    public func appLifecycleChanged(_ state: AppLifecycleState) throws -> String {
        try emit(event: .appLifecycleChanged(state: state))
    }

    @discardableResult
    public func networkReachabilityChanged(
        _ reachability: NetworkReachability
    ) throws -> String {
        try emit(event: .networkReachabilityChanged(reachability: reachability))
    }
}
