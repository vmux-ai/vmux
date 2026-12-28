import Foundation

public let BRIDGE_PROTOCOL_VERSION: UInt32 = 1

public enum BridgeWireError: Error, Equatable, Sendable, LocalizedError {
    case invalidJson(String)
    case unsupportedVersion(expected: UInt32, actual: UInt32)

    public var errorDescription: String? {
        switch self {
        case .invalidJson(let message):
            return "invalid bridge JSON: \(message)"
        case .unsupportedVersion(let expected, let actual):
            return "unsupported bridge protocol version \(actual) (expected \(expected))"
        }
    }
}

public enum HapticStyle: String, Codable, CaseIterable, Equatable, Hashable, Sendable {
    case light
    case medium
    case heavy
    case selection
    case success
    case warning
    case error
}

public enum BiometricKind: String, Codable, CaseIterable, Equatable, Hashable, Sendable {
    case none
    case faceId = "face_id"
    case touchId = "touch_id"
    case fingerprint
    case deviceCredential = "device_credential"
}

public enum BarcodeFormat: String, Codable, CaseIterable, Equatable, Hashable, Sendable {
    case qr
    case ean13
    case code128
    case pdf417
}

public enum PermissionKind: String, Codable, CaseIterable, Equatable, Hashable, Sendable {
    case camera
    case photos
    case microphone
    case notifications
    case location
}

public enum PermissionStatus: String, Codable, CaseIterable, Equatable, Hashable, Sendable {
    case unknown
    case granted
    case denied
    case restricted
}

public enum AppLifecycleState: String, Codable, CaseIterable, Equatable, Hashable, Sendable {
    case foreground
    case inactive
    case background
}

public enum NetworkReachability: String, Codable, CaseIterable, Equatable, Hashable, Sendable {
    case unknown
    case offline
    case wifi
    case cellular
    case ethernet
}

public enum SystemBarsStyle: String, Codable, CaseIterable, Equatable, Hashable, Sendable {
    case auto
    case light
    case dark
}

public enum ScreenOrientation: String, Codable, CaseIterable, Equatable, Hashable, Sendable {
    case auto
    case portrait
    case landscape
}

public struct SoftKeyboardMetrics: Codable, Equatable, Hashable, Sendable {
    public var visible: Bool
    public var height: Float
    public var animationDurationMs: UInt32

    public init(
        visible: Bool = false,
        height: Float = 0,
        animationDurationMs: UInt32 = 0
    ) {
        self.visible = visible
        self.height = height
        self.animationDurationMs = animationDurationMs
    }

    private enum CodingKeys: String, CodingKey {
        case visible
        case height
        case animationDurationMs = "animation_duration_ms"
    }
}

public struct SafeAreaInsets: Codable, Equatable, Hashable, Sendable {
    public var top: Float
    public var right: Float
    public var bottom: Float
    public var left: Float

    public init(top: Float = 0, right: Float = 0, bottom: Float = 0, left: Float = 0) {
        self.top = top
        self.right = right
        self.bottom = bottom
        self.left = left
    }
}

public struct BiometricAvailability: Codable, Equatable, Hashable, Sendable {
    public var kind: BiometricKind
    public var enrolled: Bool
    public var deviceCredentialAvailable: Bool

    public init(
        kind: BiometricKind = .none,
        enrolled: Bool = false,
        deviceCredentialAvailable: Bool = false
    ) {
        self.kind = kind
        self.enrolled = enrolled
        self.deviceCredentialAvailable = deviceCredentialAvailable
    }

    private enum CodingKeys: String, CodingKey {
        case kind
        case enrolled
        case deviceCredentialAvailable = "device_credential_available"
    }
}

public struct BridgeHostEnvelope: Codable, Equatable, Sendable {
    public let version: UInt32
    public let command: BridgeHostCommand

    public init(version: UInt32 = BRIDGE_PROTOCOL_VERSION, command: BridgeHostCommand) {
        self.version = version
        self.command = command
    }

    public static func decode(from json: String) throws -> BridgeHostEnvelope {
        guard let data = json.data(using: .utf8) else {
            throw BridgeWireError.invalidJson("input is not valid UTF-8")
        }
        return try decode(from: data)
    }

    public static func decode(from data: Data) throws -> BridgeHostEnvelope {
        try validateEnvelopeVersion(in: data)
        do {
            let envelope = try JSONDecoder().decode(BridgeHostEnvelope.self, from: data)
            if envelope.version != BRIDGE_PROTOCOL_VERSION {
                throw BridgeWireError.unsupportedVersion(
                    expected: BRIDGE_PROTOCOL_VERSION,
                    actual: envelope.version
                )
            }
            return envelope
        } catch let error as BridgeWireError {
            throw error
        } catch {
            throw BridgeWireError.invalidJson(error.localizedDescription)
        }
    }

    public func encodeData() throws -> Data {
        if version != BRIDGE_PROTOCOL_VERSION {
            throw BridgeWireError.unsupportedVersion(
                expected: BRIDGE_PROTOCOL_VERSION,
                actual: version
            )
        }
        do {
            return try makeBridgeJSONEncoder().encode(self)
        } catch {
            throw BridgeWireError.invalidJson(error.localizedDescription)
        }
    }

    public func encodeJSON() throws -> String {
        let data = try encodeData()
        guard let string = String(data: data, encoding: .utf8) else {
            throw BridgeWireError.invalidJson("encoded JSON is not valid UTF-8")
        }
        return string
    }
}

public enum BridgeHostCommand: Codable, Equatable, Sendable {
    case triggerHaptic(style: HapticStyle)
    case requestBiometricAuth(requestId: UInt64, reason: String, allowDeviceCredential: Bool)
    case shareContent(requestId: UInt64, title: String?, text: String?, url: String?)
    case scanBarcode(requestId: UInt64, formats: [BarcodeFormat])
    case registerPush
    case requestPermission(requestId: UInt64, kind: PermissionKind)
    case openAppSettings(requestId: UInt64)
    case updateSystemBars(style: SystemBarsStyle, translucent: Bool)
    case lockOrientation(orientation: ScreenOrientation)
    case setKeepAwake(enabled: Bool)

    private enum CommandType: String, Codable {
        case triggerHaptic = "trigger_haptic"
        case requestBiometricAuth = "request_biometric_auth"
        case shareContent = "share_content"
        case scanBarcode = "scan_barcode"
        case registerPush = "register_push"
        case requestPermission = "request_permission"
        case openAppSettings = "open_app_settings"
        case updateSystemBars = "update_system_bars"
        case lockOrientation = "lock_orientation"
        case setKeepAwake = "set_keep_awake"
    }

    private enum CodingKeys: String, CodingKey {
        case type
        case style
        case requestId = "request_id"
        case reason
        case allowDeviceCredential = "allow_device_credential"
        case title
        case text
        case url
        case formats
        case kind
        case translucent
        case orientation
        case enabled
    }

    public init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        let type = try container.decode(CommandType.self, forKey: .type)
        switch type {
        case .triggerHaptic:
            let style = try container.decode(HapticStyle.self, forKey: .style)
            self = .triggerHaptic(style: style)
        case .requestBiometricAuth:
            let requestId = try container.decode(UInt64.self, forKey: .requestId)
            let reason = try container.decode(String.self, forKey: .reason)
            let allowDeviceCredential = try container.decode(
                Bool.self,
                forKey: .allowDeviceCredential
            )
            self = .requestBiometricAuth(
                requestId: requestId,
                reason: reason,
                allowDeviceCredential: allowDeviceCredential
            )
        case .shareContent:
            let requestId = try container.decode(UInt64.self, forKey: .requestId)
            let title = try container.decodeIfPresent(String.self, forKey: .title)
            let text = try container.decodeIfPresent(String.self, forKey: .text)
            let url = try container.decodeIfPresent(String.self, forKey: .url)
            self = .shareContent(requestId: requestId, title: title, text: text, url: url)
        case .scanBarcode:
            let requestId = try container.decode(UInt64.self, forKey: .requestId)
            let formats = try container.decode([BarcodeFormat].self, forKey: .formats)
            self = .scanBarcode(requestId: requestId, formats: formats)
        case .registerPush:
            self = .registerPush
        case .requestPermission:
            let requestId = try container.decode(UInt64.self, forKey: .requestId)
            let kind = try container.decode(PermissionKind.self, forKey: .kind)
            self = .requestPermission(requestId: requestId, kind: kind)
        case .openAppSettings:
            let requestId = try container.decode(UInt64.self, forKey: .requestId)
            self = .openAppSettings(requestId: requestId)
        case .updateSystemBars:
            let style = try container.decode(SystemBarsStyle.self, forKey: .style)
            let translucent = try container.decode(Bool.self, forKey: .translucent)
            self = .updateSystemBars(style: style, translucent: translucent)
        case .lockOrientation:
            let orientation = try container.decode(ScreenOrientation.self, forKey: .orientation)
            self = .lockOrientation(orientation: orientation)
        case .setKeepAwake:
            let enabled = try container.decode(Bool.self, forKey: .enabled)
            self = .setKeepAwake(enabled: enabled)
        }
    }

    public func encode(to encoder: Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        switch self {
        case .triggerHaptic(let style):
            try container.encode(CommandType.triggerHaptic, forKey: .type)
            try container.encode(style, forKey: .style)
        case .requestBiometricAuth(let requestId, let reason, let allowDeviceCredential):
            try container.encode(CommandType.requestBiometricAuth, forKey: .type)
            try container.encode(requestId, forKey: .requestId)
            try container.encode(reason, forKey: .reason)
            try container.encode(allowDeviceCredential, forKey: .allowDeviceCredential)
        case .shareContent(let requestId, let title, let text, let url):
            try container.encode(CommandType.shareContent, forKey: .type)
            try container.encode(requestId, forKey: .requestId)
            try container.encode(title, forKey: .title)
            try container.encode(text, forKey: .text)
            try container.encode(url, forKey: .url)
        case .scanBarcode(let requestId, let formats):
            try container.encode(CommandType.scanBarcode, forKey: .type)
            try container.encode(requestId, forKey: .requestId)
            try container.encode(formats, forKey: .formats)
        case .registerPush:
            try container.encode(CommandType.registerPush, forKey: .type)
        case .requestPermission(let requestId, let kind):
            try container.encode(CommandType.requestPermission, forKey: .type)
            try container.encode(requestId, forKey: .requestId)
            try container.encode(kind, forKey: .kind)
        case .openAppSettings(let requestId):
            try container.encode(CommandType.openAppSettings, forKey: .type)
            try container.encode(requestId, forKey: .requestId)
        case .updateSystemBars(let style, let translucent):
            try container.encode(CommandType.updateSystemBars, forKey: .type)
            try container.encode(style, forKey: .style)
            try container.encode(translucent, forKey: .translucent)
        case .lockOrientation(let orientation):
            try container.encode(CommandType.lockOrientation, forKey: .type)
            try container.encode(orientation, forKey: .orientation)
        case .setKeepAwake(let enabled):
            try container.encode(CommandType.setKeepAwake, forKey: .type)
            try container.encode(enabled, forKey: .enabled)
        }
    }
}

public struct BridgeNativeEnvelope: Codable, Equatable, Sendable {
    public let version: UInt32
    public let event: BridgeNativeEvent

    public init(version: UInt32 = BRIDGE_PROTOCOL_VERSION, event: BridgeNativeEvent) {
        self.version = version
        self.event = event
    }

    public static func decode(from json: String) throws -> BridgeNativeEnvelope {
        guard let data = json.data(using: .utf8) else {
            throw BridgeWireError.invalidJson("input is not valid UTF-8")
        }
        return try decode(from: data)
    }

    public static func decode(from data: Data) throws -> BridgeNativeEnvelope {
        try validateEnvelopeVersion(in: data)
        do {
            let envelope = try JSONDecoder().decode(BridgeNativeEnvelope.self, from: data)
            if envelope.version != BRIDGE_PROTOCOL_VERSION {
                throw BridgeWireError.unsupportedVersion(
                    expected: BRIDGE_PROTOCOL_VERSION,
                    actual: envelope.version
                )
            }
            return envelope
        } catch let error as BridgeWireError {
            throw error
        } catch {
            throw BridgeWireError.invalidJson(error.localizedDescription)
        }
    }

    public func encodeData() throws -> Data {
        if version != BRIDGE_PROTOCOL_VERSION {
            throw BridgeWireError.unsupportedVersion(
                expected: BRIDGE_PROTOCOL_VERSION,
                actual: version
            )
        }
        do {
            return try makeBridgeJSONEncoder().encode(self)
        } catch {
            throw BridgeWireError.invalidJson(error.localizedDescription)
        }
    }

    public func encodeJSON() throws -> String {
        let data = try encodeData()
        guard let string = String(data: data, encoding: .utf8) else {
            throw BridgeWireError.invalidJson("encoded JSON is not valid UTF-8")
        }
        return string
    }
}

public enum BridgeNativeEvent: Codable, Equatable, Sendable {
    case safeAreaInsetsUpdated(top: Float, right: Float, bottom: Float, left: Float)
    case biometricAvailabilityUpdated(
        kind: BiometricKind,
        enrolled: Bool,
        deviceCredentialAvailable: Bool
    )
    case biometricAuthCompleted(requestId: UInt64, authenticated: Bool, error: String?)
    case shareContentCompleted(requestId: UInt64, completed: Bool, error: String?)
    case barcodeScanCompleted(
        requestId: UInt64,
        value: String?,
        format: BarcodeFormat?,
        cancelled: Bool,
        error: String?
    )
    case pushTokenReceived(token: String)
    case pushMessageReceived(title: String?, body: String?, payloadJson: String)
    case permissionStatusChanged(requestId: UInt64?, kind: PermissionKind, status: PermissionStatus)
    case keyboardMetricsChanged(visible: Bool, height: Float, animationDurationMs: UInt32)
    case appLifecycleChanged(state: AppLifecycleState)
    case networkReachabilityChanged(reachability: NetworkReachability)

    private enum EventType: String, Codable {
        case safeAreaInsetsUpdated = "safe_area_insets_updated"
        case biometricAvailabilityUpdated = "biometric_availability_updated"
        case biometricAuthCompleted = "biometric_auth_completed"
        case shareContentCompleted = "share_content_completed"
        case barcodeScanCompleted = "barcode_scan_completed"
        case pushTokenReceived = "push_token_received"
        case pushMessageReceived = "push_message_received"
        case permissionStatusChanged = "permission_status_changed"
        case keyboardMetricsChanged = "keyboard_metrics_changed"
        case appLifecycleChanged = "app_lifecycle_changed"
        case networkReachabilityChanged = "network_reachability_changed"
    }

    private enum CodingKeys: String, CodingKey {
        case type
        case top
        case right
        case bottom
        case left
        case kind
        case enrolled
        case deviceCredentialAvailable = "device_credential_available"
        case requestId = "request_id"
        case authenticated
        case error
        case completed
        case value
        case format
        case cancelled
        case token
        case title
        case body
        case payloadJson = "payload_json"
        case status
        case visible
        case height
        case animationDurationMs = "animation_duration_ms"
        case state
        case reachability
    }

    public init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        let type = try container.decode(EventType.self, forKey: .type)
        switch type {
        case .safeAreaInsetsUpdated:
            let top = try container.decode(Float.self, forKey: .top)
            let right = try container.decode(Float.self, forKey: .right)
            let bottom = try container.decode(Float.self, forKey: .bottom)
            let left = try container.decode(Float.self, forKey: .left)
            self = .safeAreaInsetsUpdated(top: top, right: right, bottom: bottom, left: left)
        case .biometricAvailabilityUpdated:
            let kind = try container.decode(BiometricKind.self, forKey: .kind)
            let enrolled = try container.decode(Bool.self, forKey: .enrolled)
            let deviceCredentialAvailable = try container.decode(
                Bool.self,
                forKey: .deviceCredentialAvailable
            )
            self = .biometricAvailabilityUpdated(
                kind: kind,
                enrolled: enrolled,
                deviceCredentialAvailable: deviceCredentialAvailable
            )
        case .biometricAuthCompleted:
            let requestId = try container.decode(UInt64.self, forKey: .requestId)
            let authenticated = try container.decode(Bool.self, forKey: .authenticated)
            let error = try container.decodeIfPresent(String.self, forKey: .error)
            self = .biometricAuthCompleted(
                requestId: requestId,
                authenticated: authenticated,
                error: error
            )
        case .shareContentCompleted:
            let requestId = try container.decode(UInt64.self, forKey: .requestId)
            let completed = try container.decode(Bool.self, forKey: .completed)
            let error = try container.decodeIfPresent(String.self, forKey: .error)
            self = .shareContentCompleted(
                requestId: requestId,
                completed: completed,
                error: error
            )
        case .barcodeScanCompleted:
            let requestId = try container.decode(UInt64.self, forKey: .requestId)
            let value = try container.decodeIfPresent(String.self, forKey: .value)
            let format = try container.decodeIfPresent(BarcodeFormat.self, forKey: .format)
            let cancelled = try container.decode(Bool.self, forKey: .cancelled)
            let error = try container.decodeIfPresent(String.self, forKey: .error)
            self = .barcodeScanCompleted(
                requestId: requestId,
                value: value,
                format: format,
                cancelled: cancelled,
                error: error
            )
        case .pushTokenReceived:
            let token = try container.decode(String.self, forKey: .token)
            self = .pushTokenReceived(token: token)
        case .pushMessageReceived:
            let title = try container.decodeIfPresent(String.self, forKey: .title)
            let body = try container.decodeIfPresent(String.self, forKey: .body)
            let payloadJson = try container.decode(String.self, forKey: .payloadJson)
            self = .pushMessageReceived(title: title, body: body, payloadJson: payloadJson)
        case .permissionStatusChanged:
            let requestId = try container.decodeIfPresent(UInt64.self, forKey: .requestId)
            let kind = try container.decode(PermissionKind.self, forKey: .kind)
            let status = try container.decode(PermissionStatus.self, forKey: .status)
            self = .permissionStatusChanged(requestId: requestId, kind: kind, status: status)
        case .keyboardMetricsChanged:
            let visible = try container.decode(Bool.self, forKey: .visible)
            let height = try container.decode(Float.self, forKey: .height)
            let animationDurationMs = try container.decode(
                UInt32.self,
                forKey: .animationDurationMs
            )
            self = .keyboardMetricsChanged(
                visible: visible,
                height: height,
                animationDurationMs: animationDurationMs
            )
        case .appLifecycleChanged:
            let state = try container.decode(AppLifecycleState.self, forKey: .state)
            self = .appLifecycleChanged(state: state)
        case .networkReachabilityChanged:
            let reachability = try container.decode(
                NetworkReachability.self,
                forKey: .reachability
            )
            self = .networkReachabilityChanged(reachability: reachability)
        }
    }

    public func encode(to encoder: Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        switch self {
        case .safeAreaInsetsUpdated(let top, let right, let bottom, let left):
            try container.encode(EventType.safeAreaInsetsUpdated, forKey: .type)
            try container.encode(top, forKey: .top)
            try container.encode(right, forKey: .right)
            try container.encode(bottom, forKey: .bottom)
            try container.encode(left, forKey: .left)
        case .biometricAvailabilityUpdated(let kind, let enrolled, let deviceCredentialAvailable):
            try container.encode(EventType.biometricAvailabilityUpdated, forKey: .type)
            try container.encode(kind, forKey: .kind)
            try container.encode(enrolled, forKey: .enrolled)
            try container.encode(deviceCredentialAvailable, forKey: .deviceCredentialAvailable)
        case .biometricAuthCompleted(let requestId, let authenticated, let error):
            try container.encode(EventType.biometricAuthCompleted, forKey: .type)
            try container.encode(requestId, forKey: .requestId)
            try container.encode(authenticated, forKey: .authenticated)
            try container.encode(error, forKey: .error)
        case .shareContentCompleted(let requestId, let completed, let error):
            try container.encode(EventType.shareContentCompleted, forKey: .type)
            try container.encode(requestId, forKey: .requestId)
            try container.encode(completed, forKey: .completed)
            try container.encode(error, forKey: .error)
        case .barcodeScanCompleted(let requestId, let value, let format, let cancelled, let error):
            try container.encode(EventType.barcodeScanCompleted, forKey: .type)
            try container.encode(requestId, forKey: .requestId)
            try container.encode(value, forKey: .value)
            try container.encode(format, forKey: .format)
            try container.encode(cancelled, forKey: .cancelled)
            try container.encode(error, forKey: .error)
        case .pushTokenReceived(let token):
            try container.encode(EventType.pushTokenReceived, forKey: .type)
            try container.encode(token, forKey: .token)
        case .pushMessageReceived(let title, let body, let payloadJson):
            try container.encode(EventType.pushMessageReceived, forKey: .type)
            try container.encode(title, forKey: .title)
            try container.encode(body, forKey: .body)
            try container.encode(payloadJson, forKey: .payloadJson)
        case .permissionStatusChanged(let requestId, let kind, let status):
            try container.encode(EventType.permissionStatusChanged, forKey: .type)
            try container.encode(requestId, forKey: .requestId)
            try container.encode(kind, forKey: .kind)
            try container.encode(status, forKey: .status)
        case .keyboardMetricsChanged(let visible, let height, let animationDurationMs):
            try container.encode(EventType.keyboardMetricsChanged, forKey: .type)
            try container.encode(visible, forKey: .visible)
            try container.encode(height, forKey: .height)
            try container.encode(animationDurationMs, forKey: .animationDurationMs)
        case .appLifecycleChanged(let state):
            try container.encode(EventType.appLifecycleChanged, forKey: .type)
            try container.encode(state, forKey: .state)
        case .networkReachabilityChanged(let reachability):
            try container.encode(EventType.networkReachabilityChanged, forKey: .type)
            try container.encode(reachability, forKey: .reachability)
        }
    }
}

private struct EnvelopeVersionProbe: Decodable {
    let version: UInt32
}

private func validateEnvelopeVersion(in data: Data) throws {
    let probe: EnvelopeVersionProbe
    do {
        probe = try JSONDecoder().decode(EnvelopeVersionProbe.self, from: data)
    } catch {
        throw BridgeWireError.invalidJson(error.localizedDescription)
    }
    if probe.version != BRIDGE_PROTOCOL_VERSION {
        throw BridgeWireError.unsupportedVersion(
            expected: BRIDGE_PROTOCOL_VERSION,
            actual: probe.version
        )
    }
}

private func makeBridgeJSONEncoder() -> JSONEncoder {
    let encoder = JSONEncoder()
    encoder.outputFormatting = [.withoutEscapingSlashes]
    return encoder
}
