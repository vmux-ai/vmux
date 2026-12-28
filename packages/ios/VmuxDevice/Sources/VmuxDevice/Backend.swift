import Foundation

public struct BiometricAuthResult: Equatable, Sendable {
    public let authenticated: Bool
    public let error: String?

    public init(authenticated: Bool, error: String? = nil) {
        self.authenticated = authenticated
        self.error = error
    }
}

public struct ShareContentResult: Equatable, Sendable {
    public let completed: Bool
    public let error: String?

    public init(completed: Bool, error: String? = nil) {
        self.completed = completed
        self.error = error
    }
}

public struct BarcodeScanResult: Equatable, Sendable {
    public let value: String?
    public let format: BarcodeFormat?
    public let cancelled: Bool
    public let error: String?

    public init(
        value: String? = nil,
        format: BarcodeFormat? = nil,
        cancelled: Bool = false,
        error: String? = nil
    ) {
        self.value = value
        self.format = format
        self.cancelled = cancelled
        self.error = error
    }
}

public protocol VmuxDeviceBackend: AnyObject {
    func triggerHaptic(style: HapticStyle)

    func requestBiometricAuth(
        requestId: UInt64,
        reason: String,
        allowDeviceCredential: Bool,
        completion: @escaping @Sendable (BiometricAuthResult) -> Void
    )

    func shareContent(
        requestId: UInt64,
        title: String?,
        text: String?,
        url: String?,
        completion: @escaping @Sendable (ShareContentResult) -> Void
    )

    func scanBarcode(
        requestId: UInt64,
        formats: [BarcodeFormat],
        completion: @escaping @Sendable (BarcodeScanResult) -> Void
    )

    func registerPush(completion: @escaping @Sendable (String?) -> Void)

    func requestPermission(
        requestId: UInt64,
        kind: PermissionKind,
        completion: @escaping @Sendable (PermissionStatus) -> Void
    )

    func openAppSettings(requestId: UInt64)

    func updateSystemBars(style: SystemBarsStyle, translucent: Bool)

    func lockOrientation(orientation: ScreenOrientation)

    func setKeepAwake(enabled: Bool)
}

public final class MockVmuxDeviceBackend: VmuxDeviceBackend {
    public struct RecordedBiometricRequest: Equatable, Sendable {
        public let requestId: UInt64
        public let reason: String
        public let allowDeviceCredential: Bool
    }

    public struct RecordedShareRequest: Equatable, Sendable {
        public let requestId: UInt64
        public let title: String?
        public let text: String?
        public let url: String?
    }

    public struct RecordedBarcodeRequest: Equatable, Sendable {
        public let requestId: UInt64
        public let formats: [BarcodeFormat]
    }

    public struct RecordedPermissionRequest: Equatable, Sendable {
        public let requestId: UInt64
        public let kind: PermissionKind
    }

    public struct RecordedSystemBarsUpdate: Equatable, Sendable {
        public let style: SystemBarsStyle
        public let translucent: Bool
    }

    public private(set) var triggeredHaptics: [HapticStyle] = []
    public private(set) var biometricRequests: [RecordedBiometricRequest] = []
    public private(set) var shareRequests: [RecordedShareRequest] = []
    public private(set) var barcodeRequests: [RecordedBarcodeRequest] = []
    public private(set) var pushRegistrationCount: Int = 0
    public private(set) var permissionRequests: [RecordedPermissionRequest] = []
    public private(set) var openAppSettingsRequestIds: [UInt64] = []
    public private(set) var systemBarsUpdates: [RecordedSystemBarsUpdate] = []
    public private(set) var orientationLocks: [ScreenOrientation] = []
    public private(set) var keepAwakeStates: [Bool] = []

    public var defaultBiometricResult: BiometricAuthResult
    public var biometricResultQueue: [BiometricAuthResult] = []

    public var defaultShareResult: ShareContentResult
    public var shareResultQueue: [ShareContentResult] = []

    public var defaultBarcodeResult: BarcodeScanResult
    public var barcodeResultQueue: [BarcodeScanResult] = []

    public var defaultPushToken: String?
    public var pushTokenQueue: [String?] = []

    public var defaultPermissionStatus: PermissionStatus
    public var permissionStatusQueue: [PermissionStatus] = []

    public init(
        defaultBiometricResult: BiometricAuthResult = BiometricAuthResult(
            authenticated: true,
            error: nil
        ),
        defaultShareResult: ShareContentResult = ShareContentResult(
            completed: true,
            error: nil
        ),
        defaultBarcodeResult: BarcodeScanResult = BarcodeScanResult(
            value: "vmux://pair/mock",
            format: .qr,
            cancelled: false,
            error: nil
        ),
        defaultPushToken: String? = "mock-apns-token",
        defaultPermissionStatus: PermissionStatus = .granted
    ) {
        self.defaultBiometricResult = defaultBiometricResult
        self.defaultShareResult = defaultShareResult
        self.defaultBarcodeResult = defaultBarcodeResult
        self.defaultPushToken = defaultPushToken
        self.defaultPermissionStatus = defaultPermissionStatus
    }

    public func triggerHaptic(style: HapticStyle) {
        triggeredHaptics.append(style)
    }

    public func requestBiometricAuth(
        requestId: UInt64,
        reason: String,
        allowDeviceCredential: Bool,
        completion: @escaping @Sendable (BiometricAuthResult) -> Void
    ) {
        biometricRequests.append(
            RecordedBiometricRequest(
                requestId: requestId,
                reason: reason,
                allowDeviceCredential: allowDeviceCredential
            )
        )
        let result =
            biometricResultQueue.isEmpty ? defaultBiometricResult : biometricResultQueue.removeFirst()
        completion(result)
    }

    public func shareContent(
        requestId: UInt64,
        title: String?,
        text: String?,
        url: String?,
        completion: @escaping @Sendable (ShareContentResult) -> Void
    ) {
        shareRequests.append(
            RecordedShareRequest(
                requestId: requestId,
                title: title,
                text: text,
                url: url
            )
        )
        let result =
            shareResultQueue.isEmpty ? defaultShareResult : shareResultQueue.removeFirst()
        completion(result)
    }

    public func scanBarcode(
        requestId: UInt64,
        formats: [BarcodeFormat],
        completion: @escaping @Sendable (BarcodeScanResult) -> Void
    ) {
        barcodeRequests.append(
            RecordedBarcodeRequest(requestId: requestId, formats: formats)
        )
        let result =
            barcodeResultQueue.isEmpty ? defaultBarcodeResult : barcodeResultQueue.removeFirst()
        completion(result)
    }

    public func registerPush(completion: @escaping @Sendable (String?) -> Void) {
        pushRegistrationCount += 1
        let token = pushTokenQueue.isEmpty ? defaultPushToken : pushTokenQueue.removeFirst()
        completion(token)
    }

    public func requestPermission(
        requestId: UInt64,
        kind: PermissionKind,
        completion: @escaping @Sendable (PermissionStatus) -> Void
    ) {
        permissionRequests.append(RecordedPermissionRequest(requestId: requestId, kind: kind))
        let status =
            permissionStatusQueue.isEmpty
            ? defaultPermissionStatus
            : permissionStatusQueue.removeFirst()
        completion(status)
    }

    public func openAppSettings(requestId: UInt64) {
        openAppSettingsRequestIds.append(requestId)
    }

    public func updateSystemBars(style: SystemBarsStyle, translucent: Bool) {
        systemBarsUpdates.append(RecordedSystemBarsUpdate(style: style, translucent: translucent))
    }

    public func lockOrientation(orientation: ScreenOrientation) {
        orientationLocks.append(orientation)
    }

    public func setKeepAwake(enabled: Bool) {
        keepAwakeStates.append(enabled)
    }

    public func reset() {
        triggeredHaptics.removeAll()
        biometricRequests.removeAll()
        shareRequests.removeAll()
        barcodeRequests.removeAll()
        pushRegistrationCount = 0
        permissionRequests.removeAll()
        openAppSettingsRequestIds.removeAll()
        systemBarsUpdates.removeAll()
        orientationLocks.removeAll()
        keepAwakeStates.removeAll()
        biometricResultQueue.removeAll()
        shareResultQueue.removeAll()
        barcodeResultQueue.removeAll()
        pushTokenQueue.removeAll()
        permissionStatusQueue.removeAll()
    }
}
