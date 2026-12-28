import Foundation
import XCTest
@testable import VmuxDevice

final class VmuxDeviceBridgeTests: XCTestCase {
    private func parseJSONObject(_ json: String) throws -> [String: Any] {
        let data = try XCTUnwrap(json.data(using: .utf8))
        let object = try JSONSerialization.jsonObject(with: data)
        return try XCTUnwrap(object as? [String: Any])
    }

    func testProtocolVersionConstant() {
        XCTAssertEqual(BRIDGE_PROTOCOL_VERSION, 1)
    }

    func testGoldenHostCommandDecodeAndEncodeParity() throws {
        for style in HapticStyle.allCases {
            let golden = #"{"version":1,"command":{"type":"trigger_haptic","style":"\#(style.rawValue)"}}"#
            let decoded = try BridgeHostEnvelope.decode(from: golden)
            let expected = BridgeHostEnvelope(command: .triggerHaptic(style: style))
            XCTAssertEqual(decoded, expected)

            let encoded = try expected.encodeJSON()
            XCTAssertEqual(try BridgeHostEnvelope.decode(from: encoded), expected)
            let root = try parseJSONObject(encoded)
            XCTAssertEqual(root["version"] as? Int, 1)
            let command = try XCTUnwrap(root["command"] as? [String: Any])
            XCTAssertEqual(command["type"] as? String, "trigger_haptic")
            XCTAssertEqual(command["style"] as? String, style.rawValue)
        }

        let biometricGolden =
            #"{"version":1,"command":{"type":"request_biometric_auth","request_id":42,"reason":"Unlock vault","allow_device_credential":true}}"#
        let biometricExpected = BridgeHostEnvelope(
            command: .requestBiometricAuth(
                requestId: 42,
                reason: "Unlock vault",
                allowDeviceCredential: true
            )
        )
        XCTAssertEqual(try BridgeHostEnvelope.decode(from: biometricGolden), biometricExpected)
        let biometricEncoded = try biometricExpected.encodeJSON()
        let biometricRoot = try parseJSONObject(biometricEncoded)
        let biometricCmd = try XCTUnwrap(biometricRoot["command"] as? [String: Any])
        XCTAssertEqual(biometricCmd["type"] as? String, "request_biometric_auth")
        XCTAssertEqual(biometricCmd["request_id"] as? UInt64, 42)
        XCTAssertEqual(biometricCmd["reason"] as? String, "Unlock vault")
        XCTAssertEqual(biometricCmd["allow_device_credential"] as? Bool, true)

        let shareGolden =
            #"{"version":1,"command":{"type":"share_content","request_id":7,"title":"Vmux","text":null,"url":"https://vmux.ai"}}"#
        let shareExpected = BridgeHostEnvelope(
            command: .shareContent(
                requestId: 7,
                title: "Vmux",
                text: nil,
                url: "https://vmux.ai"
            )
        )
        XCTAssertEqual(try BridgeHostEnvelope.decode(from: shareGolden), shareExpected)
        let shareEncoded = try shareExpected.encodeJSON()
        XCTAssertTrue(shareEncoded.contains("https://vmux.ai"), "must not escape slashes")
        let shareCmd = try XCTUnwrap(try parseJSONObject(shareEncoded)["command"] as? [String: Any])
        XCTAssertEqual(shareCmd["type"] as? String, "share_content")
        XCTAssertEqual(shareCmd["request_id"] as? UInt64, 7)
        XCTAssertEqual(shareCmd["title"] as? String, "Vmux")
        XCTAssertTrue(shareCmd["text"] is NSNull)
        XCTAssertEqual(shareCmd["url"] as? String, "https://vmux.ai")

        let shareOmittedFields =
            #"{"version":1,"command":{"type":"share_content","request_id":8,"url":"https://vmux.ai"}}"#
        XCTAssertEqual(
            try BridgeHostEnvelope.decode(from: shareOmittedFields),
            BridgeHostEnvelope(
                command: .shareContent(
                    requestId: 8,
                    title: nil,
                    text: nil,
                    url: "https://vmux.ai"
                )
            )
        )

        let barcodeGolden =
            #"{"version":1,"command":{"type":"scan_barcode","request_id":11,"formats":["qr","ean13","code128","pdf417"]}}"#
        let barcodeExpected = BridgeHostEnvelope(
            command: .scanBarcode(
                requestId: 11,
                formats: [.qr, .ean13, .code128, .pdf417]
            )
        )
        XCTAssertEqual(try BridgeHostEnvelope.decode(from: barcodeGolden), barcodeExpected)
        let barcodeCmd = try XCTUnwrap(
            try parseJSONObject(try barcodeExpected.encodeJSON())["command"] as? [String: Any]
        )
        XCTAssertEqual(barcodeCmd["type"] as? String, "scan_barcode")
        XCTAssertEqual(barcodeCmd["request_id"] as? UInt64, 11)
        XCTAssertEqual(
            barcodeCmd["formats"] as? [String],
            ["qr", "ean13", "code128", "pdf417"]
        )

        let pushGolden = #"{"version":1,"command":{"type":"register_push"}}"#
        let pushExpected = BridgeHostEnvelope(command: .registerPush)
        XCTAssertEqual(try BridgeHostEnvelope.decode(from: pushGolden), pushExpected)
        let pushCmd = try XCTUnwrap(
            try parseJSONObject(try pushExpected.encodeJSON())["command"] as? [String: Any]
        )
        XCTAssertEqual(pushCmd.count, 1)
        XCTAssertEqual(pushCmd["type"] as? String, "register_push")
    }

    func testGoldenNativeEventDecodeAndEncodeParity() throws {
        let safeAreaGolden =
            #"{"version":1,"event":{"type":"safe_area_insets_updated","top":59.0,"right":0.0,"bottom":34.0,"left":0.0}}"#
        let safeAreaExpected = BridgeNativeEnvelope(
            event: .safeAreaInsetsUpdated(top: 59.0, right: 0.0, bottom: 34.0, left: 0.0)
        )
        XCTAssertEqual(try BridgeNativeEnvelope.decode(from: safeAreaGolden), safeAreaExpected)
        XCTAssertEqual(
            try BridgeNativeEnvelope.decode(from: try safeAreaExpected.encodeJSON()),
            safeAreaExpected
        )

        for kind in BiometricKind.allCases {
            let golden =
                #"{"version":1,"event":{"type":"biometric_availability_updated","kind":"\#(kind.rawValue)","enrolled":true,"device_credential_available":false}}"#
            let expected = BridgeNativeEnvelope(
                event: .biometricAvailabilityUpdated(
                    kind: kind,
                    enrolled: true,
                    deviceCredentialAvailable: false
                )
            )
            XCTAssertEqual(try BridgeNativeEnvelope.decode(from: golden), expected)
            let eventObj = try XCTUnwrap(
                try parseJSONObject(try expected.encodeJSON())["event"] as? [String: Any]
            )
            XCTAssertEqual(eventObj["type"] as? String, "biometric_availability_updated")
            XCTAssertEqual(eventObj["kind"] as? String, kind.rawValue)
            XCTAssertEqual(eventObj["enrolled"] as? Bool, true)
            XCTAssertEqual(eventObj["device_credential_available"] as? Bool, false)
        }

        let bioAuthGolden =
            #"{"version":1,"event":{"type":"biometric_auth_completed","request_id":42,"authenticated":false,"error":"cancelled"}}"#
        let bioAuthExpected = BridgeNativeEnvelope(
            event: .biometricAuthCompleted(
                requestId: 42,
                authenticated: false,
                error: "cancelled"
            )
        )
        XCTAssertEqual(try BridgeNativeEnvelope.decode(from: bioAuthGolden), bioAuthExpected)
        let bioAuthSuccess = BridgeNativeEnvelope(
            event: .biometricAuthCompleted(requestId: 42, authenticated: true, error: nil)
        )
        let bioAuthObj = try XCTUnwrap(
            try parseJSONObject(try bioAuthSuccess.encodeJSON())["event"] as? [String: Any]
        )
        XCTAssertTrue(bioAuthObj["error"] is NSNull)

        let shareGolden =
            #"{"version":1,"event":{"type":"share_content_completed","request_id":7,"completed":true,"error":null}}"#
        let shareExpected = BridgeNativeEnvelope(
            event: .shareContentCompleted(requestId: 7, completed: true, error: nil)
        )
        XCTAssertEqual(try BridgeNativeEnvelope.decode(from: shareGolden), shareExpected)
        let shareObj = try XCTUnwrap(
            try parseJSONObject(try shareExpected.encodeJSON())["event"] as? [String: Any]
        )
        XCTAssertEqual(shareObj["type"] as? String, "share_content_completed")
        XCTAssertEqual(shareObj["request_id"] as? UInt64, 7)
        XCTAssertEqual(shareObj["completed"] as? Bool, true)
        XCTAssertTrue(shareObj["error"] is NSNull)

        let barcodeGolden =
            #"{"version":1,"event":{"type":"barcode_scan_completed","request_id":11,"value":"vmux://pair/abc123","format":"qr","cancelled":false,"error":null}}"#
        let barcodeExpected = BridgeNativeEnvelope(
            event: .barcodeScanCompleted(
                requestId: 11,
                value: "vmux://pair/abc123",
                format: .qr,
                cancelled: false,
                error: nil
            )
        )
        XCTAssertEqual(try BridgeNativeEnvelope.decode(from: barcodeGolden), barcodeExpected)
        let barcodeEncoded = try barcodeExpected.encodeJSON()
        XCTAssertTrue(barcodeEncoded.contains("vmux://pair/abc123"))
        let barcodeObj = try XCTUnwrap(try parseJSONObject(barcodeEncoded)["event"] as? [String: Any])
        XCTAssertEqual(barcodeObj["type"] as? String, "barcode_scan_completed")
        XCTAssertEqual(barcodeObj["format"] as? String, "qr")
        XCTAssertEqual(barcodeObj["cancelled"] as? Bool, false)
        XCTAssertTrue(barcodeObj["error"] is NSNull)

        let pushTokenGolden =
            #"{"version":1,"event":{"type":"push_token_received","token":"apns-token-987"}}"#
        let pushTokenExpected = BridgeNativeEnvelope(
            event: .pushTokenReceived(token: "apns-token-987")
        )
        XCTAssertEqual(try BridgeNativeEnvelope.decode(from: pushTokenGolden), pushTokenExpected)
        XCTAssertEqual(
            try BridgeNativeEnvelope.decode(from: try pushTokenExpected.encodeJSON()),
            pushTokenExpected
        )

        let pushMsgGolden =
            #"{"version":1,"event":{"type":"push_message_received","title":"Build Finished","body":"PR #989 passed CI","payload_json":"{\"pr\":989}"}}"#
        let pushMsgExpected = BridgeNativeEnvelope(
            event: .pushMessageReceived(
                title: "Build Finished",
                body: "PR #989 passed CI",
                payloadJson: #"{"pr":989}"#
            )
        )
        XCTAssertEqual(try BridgeNativeEnvelope.decode(from: pushMsgGolden), pushMsgExpected)
        let pushMsgObj = try XCTUnwrap(
            try parseJSONObject(try pushMsgExpected.encodeJSON())["event"] as? [String: Any]
        )
        XCTAssertEqual(pushMsgObj["type"] as? String, "push_message_received")
        XCTAssertEqual(pushMsgObj["payload_json"] as? String, #"{"pr":989}"#)
    }

    func testUnsupportedVersionRejectedOnDecodeAndEncode() {
        let badHostJson = #"{"version":2,"command":{"type":"register_push"}}"#
        XCTAssertThrowsError(try BridgeHostEnvelope.decode(from: badHostJson)) { error in
            XCTAssertEqual(
                error as? BridgeWireError,
                .unsupportedVersion(expected: 1, actual: 2)
            )
        }

        let futureHostJson = #"{"version":9,"command":{"type":"future_command"}}"#
        XCTAssertThrowsError(try BridgeHostEnvelope.decode(from: futureHostJson)) { error in
            XCTAssertEqual(
                error as? BridgeWireError,
                .unsupportedVersion(expected: 1, actual: 9)
            )
        }

        let badNativeJson =
            #"{"version":2,"event":{"type":"push_token_received","token":"x"}}"#
        XCTAssertThrowsError(try BridgeNativeEnvelope.decode(from: badNativeJson)) { error in
            XCTAssertEqual(
                error as? BridgeWireError,
                .unsupportedVersion(expected: 1, actual: 2)
            )
        }

        let badHostEnvelope = BridgeHostEnvelope(version: 99, command: .registerPush)
        XCTAssertThrowsError(try badHostEnvelope.encodeJSON()) { error in
            XCTAssertEqual(
                error as? BridgeWireError,
                .unsupportedVersion(expected: 1, actual: 99)
            )
        }

        let badNativeEnvelope = BridgeNativeEnvelope(
            version: 99,
            event: .pushTokenReceived(token: "x")
        )
        XCTAssertThrowsError(try badNativeEnvelope.encodeJSON()) { error in
            XCTAssertEqual(
                error as? BridgeWireError,
                .unsupportedVersion(expected: 1, actual: 99)
            )
        }
    }

    func testInvalidJsonRejected() {
        let malformedInputs = [
            "{not-json}",
            #"{"version":1,"command":{"type":"unknown_cmd"}}"#,
            #"{"version":1,"command":{"type":"trigger_haptic","style":"turbo"}}"#,
            #"{"command":{"type":"register_push"}}"#,
        ]
        for input in malformedInputs {
            XCTAssertThrowsError(try BridgeHostEnvelope.decode(from: input)) { error in
                guard case .invalidJson = error as? BridgeWireError else {
                    return XCTFail("expected invalidJson for \(input), got \(error)")
                }
            }
        }

        XCTAssertThrowsError(try BridgeNativeEnvelope.decode(from: "{broken")) { error in
            guard case .invalidJson = error as? BridgeWireError else {
                return XCTFail("expected invalidJson, got \(error)")
            }
        }
    }

    func testBridgeDispatchesAllCommandsAndEmitsNativeEvents() throws {
        let backend = MockVmuxDeviceBackend()
        var emitted: [String] = []
        let bridge = VmuxDeviceBridge(backend: backend) { json in
            emitted.append(json)
        }

        try bridge.handleHostMessage(
            json: #"{"version":1,"command":{"type":"trigger_haptic","style":"selection"}}"#
        )
        XCTAssertEqual(backend.triggeredHaptics, [.selection])
        XCTAssertTrue(emitted.isEmpty)

        backend.biometricResultQueue = [
            BiometricAuthResult(authenticated: true, error: nil),
            BiometricAuthResult(authenticated: false, error: "user cancelled"),
        ]
        try bridge.handleHostMessage(
            json: #"{"version":1,"command":{"type":"request_biometric_auth","request_id":42,"reason":"Unlock vault","allow_device_credential":true}}"#
        )
        try bridge.handleHostMessage(
            json: #"{"version":1,"command":{"type":"request_biometric_auth","request_id":43,"reason":"Approve transfer","allow_device_credential":false}}"#
        )
        XCTAssertEqual(
            backend.biometricRequests,
            [
                .init(requestId: 42, reason: "Unlock vault", allowDeviceCredential: true),
                .init(requestId: 43, reason: "Approve transfer", allowDeviceCredential: false),
            ]
        )

        backend.shareResultQueue = [ShareContentResult(completed: true, error: nil)]
        try bridge.handleHostMessage(
            json: #"{"version":1,"command":{"type":"share_content","request_id":7,"title":"Vmux","text":"Check out Vmux","url":"https://vmux.ai"}}"#
        )
        XCTAssertEqual(
            backend.shareRequests,
            [.init(requestId: 7, title: "Vmux", text: "Check out Vmux", url: "https://vmux.ai")]
        )

        backend.barcodeResultQueue = [
            BarcodeScanResult(
                value: "0123456789012",
                format: .ean13,
                cancelled: false,
                error: nil
            ),
            BarcodeScanResult(value: nil, format: nil, cancelled: true, error: nil),
        ]
        try bridge.handleHostMessage(
            json: #"{"version":1,"command":{"type":"scan_barcode","request_id":11,"formats":["qr","ean13"]}}"#
        )
        try bridge.handleHostMessage(
            json: #"{"version":1,"command":{"type":"scan_barcode","request_id":12,"formats":["code128"]}}"#
        )
        XCTAssertEqual(
            backend.barcodeRequests,
            [
                .init(requestId: 11, formats: [.qr, .ean13]),
                .init(requestId: 12, formats: [.code128]),
            ]
        )

        backend.pushTokenQueue = ["apns-token-987", nil]
        try bridge.handleHostMessage(
            json: #"{"version":1,"command":{"type":"register_push"}}"#
        )
        try bridge.handleHostMessage(
            json: #"{"version":1,"command":{"type":"register_push"}}"#
        )
        XCTAssertEqual(backend.pushRegistrationCount, 2)

        let decodedEvents = try emitted.map { try BridgeNativeEnvelope.decode(from: $0).event }
        XCTAssertEqual(
            decodedEvents,
            [
                .biometricAuthCompleted(requestId: 42, authenticated: true, error: nil),
                .biometricAuthCompleted(
                    requestId: 43,
                    authenticated: false,
                    error: "user cancelled"
                ),
                .shareContentCompleted(requestId: 7, completed: true, error: nil),
                .barcodeScanCompleted(
                    requestId: 11,
                    value: "0123456789012",
                    format: .ean13,
                    cancelled: false,
                    error: nil
                ),
                .barcodeScanCompleted(
                    requestId: 12,
                    value: nil,
                    format: nil,
                    cancelled: true,
                    error: nil
                ),
                .pushTokenReceived(token: "apns-token-987"),
            ]
        )
    }

    func testBridgeDirectNativeEmitters() throws {
        let backend = MockVmuxDeviceBackend()
        var emitted: [String] = []
        let bridge = VmuxDeviceBridge(backend: backend) { emitted.append($0) }

        try bridge.safeAreaUpdated(top: 59, right: 0, bottom: 34, left: 0)
        try bridge.biometricAvailabilityUpdated(
            kind: .faceId,
            enrolled: true,
            deviceCredentialAvailable: true
        )
        try bridge.pushMessageReceived(
            title: "Build Finished",
            body: "PR #989 passed CI",
            payloadJson: #"{"pr":989}"#
        )

        let decoded = try emitted.map { try BridgeNativeEnvelope.decode(from: $0).event }
        XCTAssertEqual(
            decoded,
            [
                .safeAreaInsetsUpdated(top: 59, right: 0, bottom: 34, left: 0),
                .biometricAvailabilityUpdated(
                    kind: .faceId,
                    enrolled: true,
                    deviceCredentialAvailable: true
                ),
                .pushMessageReceived(
                    title: "Build Finished",
                    body: "PR #989 passed CI",
                    payloadJson: #"{"pr":989}"#
                ),
            ]
        )
    }

    #if canImport(WebKit)
    func testWebViewJavascriptDispatchEscapesPayloadSafely() {
        let payload = "{\"payload_json\":\"line1\\nline2\\\"quote\\\"\"}\u{2028}"
        let expr = VmuxWebViewBridge.javascriptDispatchExpression(eventJSON: payload)
        XCTAssertTrue(expr.hasPrefix("if (typeof window.__vmuxDeviceReceive === \"function\") {"))
        XCTAssertTrue(expr.contains("\\u2028"))
        XCTAssertFalse(expr.contains("\u{2028}"))
    }
    #endif
}
