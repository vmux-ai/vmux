package ai.vmux.device

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test

class VmuxDeviceBridgeTest {
    @Test
    fun protocolVersionIsOne() {
        assertEquals(1, BRIDGE_PROTOCOL_VERSION)
    }

    @Test
    fun goldenHostCommandDecodeAndEncodeParity() {
        for (style in HapticStyle.entries) {
            val golden =
                """{"version":1,"command":{"type":"trigger_haptic","style":"${style.wireValue}"}}"""
            val expected = BridgeHostEnvelope(
                command = BridgeHostCommand.TriggerHaptic(style = style),
            )
            assertEquals(expected, BridgeHostEnvelope.decodeJson(golden))
            assertEquals(golden, expected.encodeJson())
        }

        val biometricGolden =
            """{"version":1,"command":{"type":"request_biometric_auth","request_id":42,"reason":"Unlock vault","allow_device_credential":true}}"""
        val biometricExpected = BridgeHostEnvelope(
            command = BridgeHostCommand.RequestBiometricAuth(
                requestId = 42L,
                reason = "Unlock vault",
                allowDeviceCredential = true,
            ),
        )
        assertEquals(biometricExpected, BridgeHostEnvelope.decodeJson(biometricGolden))
        assertEquals(biometricGolden, biometricExpected.encodeJson())

        val shareGolden =
            """{"version":1,"command":{"type":"share_content","request_id":7,"title":"Vmux","text":null,"url":"https://vmux.ai"}}"""
        val shareExpected = BridgeHostEnvelope(
            command = BridgeHostCommand.ShareContent(
                requestId = 7L,
                title = "Vmux",
                text = null,
                url = "https://vmux.ai",
            ),
        )
        assertEquals(shareExpected, BridgeHostEnvelope.decodeJson(shareGolden))
        assertEquals(shareGolden, shareExpected.encodeJson())

        val shareOmitted =
            """{"version":1,"command":{"type":"share_content","request_id":8,"url":"https://vmux.ai"}}"""
        assertEquals(
            BridgeHostEnvelope(
                command = BridgeHostCommand.ShareContent(
                    requestId = 8L,
                    title = null,
                    text = null,
                    url = "https://vmux.ai",
                ),
            ),
            BridgeHostEnvelope.decodeJson(shareOmitted),
        )

        val barcodeGolden =
            """{"version":1,"command":{"type":"scan_barcode","request_id":11,"formats":["qr","ean13","code128","pdf417"]}}"""
        val barcodeExpected = BridgeHostEnvelope(
            command = BridgeHostCommand.ScanBarcode(
                requestId = 11L,
                formats = listOf(
                    BarcodeFormat.QR,
                    BarcodeFormat.EAN13,
                    BarcodeFormat.CODE128,
                    BarcodeFormat.PDF417,
                ),
            ),
        )
        assertEquals(barcodeExpected, BridgeHostEnvelope.decodeJson(barcodeGolden))
        assertEquals(barcodeGolden, barcodeExpected.encodeJson())

        val pushGolden = """{"version":1,"command":{"type":"register_push"}}"""
        val pushExpected = BridgeHostEnvelope(command = BridgeHostCommand.RegisterPush)
        assertEquals(pushExpected, BridgeHostEnvelope.decodeJson(pushGolden))
        assertEquals(pushGolden, pushExpected.encodeJson())
    }

    @Test
    fun goldenNativeEventDecodeAndEncodeParity() {
        val safeAreaGolden =
            """{"version":1,"event":{"type":"safe_area_insets_updated","top":59.0,"right":0.0,"bottom":34.0,"left":0.0}}"""
        val safeAreaExpected = BridgeNativeEnvelope(
            event = BridgeNativeEvent.SafeAreaInsetsUpdated(
                top = 59.0f,
                right = 0.0f,
                bottom = 34.0f,
                left = 0.0f,
            ),
        )
        assertEquals(safeAreaExpected, BridgeNativeEnvelope.decodeJson(safeAreaGolden))
        assertEquals(safeAreaGolden, safeAreaExpected.encodeJson())

        for (kind in BiometricKind.entries) {
            val golden =
                """{"version":1,"event":{"type":"biometric_availability_updated","kind":"${kind.wireValue}","enrolled":true,"device_credential_available":false}}"""
            val expected = BridgeNativeEnvelope(
                event = BridgeNativeEvent.BiometricAvailabilityUpdated(
                    kind = kind,
                    enrolled = true,
                    deviceCredentialAvailable = false,
                ),
            )
            assertEquals(expected, BridgeNativeEnvelope.decodeJson(golden))
            assertEquals(golden, expected.encodeJson())
        }

        val bioAuthGolden =
            """{"version":1,"event":{"type":"biometric_auth_completed","request_id":42,"authenticated":false,"error":"cancelled"}}"""
        val bioAuthExpected = BridgeNativeEnvelope(
            event = BridgeNativeEvent.BiometricAuthCompleted(
                requestId = 42L,
                authenticated = false,
                error = "cancelled",
            ),
        )
        assertEquals(bioAuthExpected, BridgeNativeEnvelope.decodeJson(bioAuthGolden))
        assertEquals(bioAuthGolden, bioAuthExpected.encodeJson())

        val shareGolden =
            """{"version":1,"event":{"type":"share_content_completed","request_id":7,"completed":true,"error":null}}"""
        val shareExpected = BridgeNativeEnvelope(
            event = BridgeNativeEvent.ShareContentCompleted(
                requestId = 7L,
                completed = true,
                error = null,
            ),
        )
        assertEquals(shareExpected, BridgeNativeEnvelope.decodeJson(shareGolden))
        assertEquals(shareGolden, shareExpected.encodeJson())

        val barcodeGolden =
            """{"version":1,"event":{"type":"barcode_scan_completed","request_id":11,"value":"vmux://pair/abc123","format":"qr","cancelled":false,"error":null}}"""
        val barcodeExpected = BridgeNativeEnvelope(
            event = BridgeNativeEvent.BarcodeScanCompleted(
                requestId = 11L,
                value = "vmux://pair/abc123",
                format = BarcodeFormat.QR,
                cancelled = false,
                error = null,
            ),
        )
        assertEquals(barcodeExpected, BridgeNativeEnvelope.decodeJson(barcodeGolden))
        assertEquals(barcodeGolden, barcodeExpected.encodeJson())

        val pushTokenGolden =
            """{"version":1,"event":{"type":"push_token_received","token":"fcm-token-987"}}"""
        val pushTokenExpected = BridgeNativeEnvelope(
            event = BridgeNativeEvent.PushTokenReceived(token = "fcm-token-987"),
        )
        assertEquals(pushTokenExpected, BridgeNativeEnvelope.decodeJson(pushTokenGolden))
        assertEquals(pushTokenGolden, pushTokenExpected.encodeJson())

        val pushMsgGolden =
            """{"version":1,"event":{"type":"push_message_received","title":"Build Finished","body":"PR #989 passed CI","payload_json":"{\"pr\":989}"}}"""
        val pushMsgExpected = BridgeNativeEnvelope(
            event = BridgeNativeEvent.PushMessageReceived(
                title = "Build Finished",
                body = "PR #989 passed CI",
                payloadJson = """{"pr":989}""",
            ),
        )
        assertEquals(pushMsgExpected, BridgeNativeEnvelope.decodeJson(pushMsgGolden))
        assertEquals(pushMsgGolden, pushMsgExpected.encodeJson())
    }

    @Test
    fun unsupportedVersionRejectedOnDecodeAndEncode() {
        expectWireError(BridgeWireError.UnsupportedVersion(expected = 1, actual = 2)) {
            BridgeHostEnvelope.decodeJson("""{"version":2,"command":{"type":"register_push"}}""")
        }
        expectWireError(BridgeWireError.UnsupportedVersion(expected = 1, actual = 9)) {
            BridgeHostEnvelope.decodeJson("""{"version":9,"command":{"type":"future_command"}}""")
        }
        expectWireError(BridgeWireError.UnsupportedVersion(expected = 1, actual = 2)) {
            BridgeNativeEnvelope.decodeJson(
                """{"version":2,"event":{"type":"push_token_received","token":"x"}}""",
            )
        }
        expectWireError(BridgeWireError.UnsupportedVersion(expected = 1, actual = 99)) {
            BridgeHostEnvelope(version = 99, command = BridgeHostCommand.RegisterPush).encodeJson()
        }
        expectWireError(BridgeWireError.UnsupportedVersion(expected = 1, actual = 99)) {
            BridgeNativeEnvelope(
                version = 99,
                event = BridgeNativeEvent.PushTokenReceived(token = "x"),
            ).encodeJson()
        }
    }

    @Test
    fun invalidJsonRejected() {
        val malformed = listOf(
            "{not-json}",
            """{"version":1,"command":{"type":"unknown_cmd"}}""",
            """{"version":1,"command":{"type":"trigger_haptic","style":"turbo"}}""",
            """{"command":{"type":"register_push"}}""",
            """{"version":1,"command":{"type":"register_push"}} trailing""",
        )
        for raw in malformed {
            try {
                BridgeHostEnvelope.decodeJson(raw)
                fail("expected BridgeWireError.InvalidJson for: $raw")
            } catch (_: BridgeWireError.InvalidJson) {
                // expected
            }
        }

        try {
            BridgeNativeEnvelope.decodeJson("{broken")
            fail("expected BridgeWireError.InvalidJson")
        } catch (_: BridgeWireError.InvalidJson) {
            // expected
        }
    }

    @Test
    fun bridgeDispatchesAllCommandsAndEmitsNativeEvents() {
        val backend = MockVmuxDeviceBackend()
        val emitted = mutableListOf<String>()
        val bridge = VmuxDeviceBridge(backend = backend) { emitted.add(it) }

        bridge.handleHostMessage(
            """{"version":1,"command":{"type":"trigger_haptic","style":"selection"}}""",
        )
        assertEquals(listOf(HapticStyle.SELECTION), backend.triggeredHaptics)
        assertTrue(emitted.isEmpty())

        backend.biometricResultQueue.addLast(BiometricAuthResult(authenticated = true, error = null))
        backend.biometricResultQueue.addLast(
            BiometricAuthResult(authenticated = false, error = "user cancelled"),
        )
        bridge.handleHostMessage(
            """{"version":1,"command":{"type":"request_biometric_auth","request_id":42,"reason":"Unlock vault","allow_device_credential":true}}""",
        )
        bridge.handleHostMessage(
            """{"version":1,"command":{"type":"request_biometric_auth","request_id":43,"reason":"Approve transfer","allow_device_credential":false}}""",
        )
        assertEquals(
            listOf(
                MockVmuxDeviceBackend.RecordedBiometricRequest(42L, "Unlock vault", true),
                MockVmuxDeviceBackend.RecordedBiometricRequest(43L, "Approve transfer", false),
            ),
            backend.biometricRequests,
        )

        backend.shareResultQueue.addLast(ShareContentResult(completed = true, error = null))
        bridge.handleHostMessage(
            """{"version":1,"command":{"type":"share_content","request_id":7,"title":"Vmux","text":"Check out Vmux","url":"https://vmux.ai"}}""",
        )
        assertEquals(
            listOf(
                MockVmuxDeviceBackend.RecordedShareRequest(
                    7L,
                    "Vmux",
                    "Check out Vmux",
                    "https://vmux.ai",
                ),
            ),
            backend.shareRequests,
        )

        backend.barcodeResultQueue.addLast(
            BarcodeScanResult(
                value = "0123456789012",
                format = BarcodeFormat.EAN13,
                cancelled = false,
                error = null,
            ),
        )
        backend.barcodeResultQueue.addLast(
            BarcodeScanResult(value = null, format = null, cancelled = true, error = null),
        )
        bridge.handleHostMessage(
            """{"version":1,"command":{"type":"scan_barcode","request_id":11,"formats":["qr","ean13"]}}""",
        )
        bridge.handleHostMessage(
            """{"version":1,"command":{"type":"scan_barcode","request_id":12,"formats":["code128"]}}""",
        )
        assertEquals(
            listOf(
                MockVmuxDeviceBackend.RecordedBarcodeRequest(
                    11L,
                    listOf(BarcodeFormat.QR, BarcodeFormat.EAN13),
                ),
                MockVmuxDeviceBackend.RecordedBarcodeRequest(
                    12L,
                    listOf(BarcodeFormat.CODE128),
                ),
            ),
            backend.barcodeRequests,
        )

        backend.pushTokenQueue.addLast("fcm-token-987")
        backend.pushTokenQueue.addLast(null)
        bridge.handleHostMessage("""{"version":1,"command":{"type":"register_push"}}""")
        bridge.handleHostMessage("""{"version":1,"command":{"type":"register_push"}}""")
        assertEquals(2, backend.pushRegistrationCount)

        val decodedEvents = emitted.map { BridgeNativeEnvelope.decodeJson(it).event }
        assertEquals(
            listOf(
                BridgeNativeEvent.BiometricAuthCompleted(42L, true, null),
                BridgeNativeEvent.BiometricAuthCompleted(43L, false, "user cancelled"),
                BridgeNativeEvent.ShareContentCompleted(7L, true, null),
                BridgeNativeEvent.BarcodeScanCompleted(
                    11L,
                    "0123456789012",
                    BarcodeFormat.EAN13,
                    false,
                    null,
                ),
                BridgeNativeEvent.BarcodeScanCompleted(12L, null, null, true, null),
                BridgeNativeEvent.PushTokenReceived("fcm-token-987"),
            ),
            decodedEvents,
        )
    }

    @Test
    fun bridgeDirectNativeEmitters() {
        val backend = MockVmuxDeviceBackend()
        val emitted = mutableListOf<String>()
        val bridge = VmuxDeviceBridge(backend = backend) { emitted.add(it) }

        bridge.safeAreaUpdated(top = 59f, right = 0f, bottom = 34f, left = 0f)
        bridge.biometricAvailabilityUpdated(
            kind = BiometricKind.FINGERPRINT,
            enrolled = true,
            deviceCredentialAvailable = true,
        )
        bridge.pushMessageReceived(
            title = "Build Finished",
            body = "PR #989 passed CI",
            payloadJson = """{"pr":989}""",
        )

        val decoded = emitted.map { BridgeNativeEnvelope.decodeJson(it).event }
        assertEquals(
            listOf(
                BridgeNativeEvent.SafeAreaInsetsUpdated(59f, 0f, 34f, 0f),
                BridgeNativeEvent.BiometricAvailabilityUpdated(
                    BiometricKind.FINGERPRINT,
                    true,
                    true,
                ),
                BridgeNativeEvent.PushMessageReceived(
                    "Build Finished",
                    "PR #989 passed CI",
                    """{"pr":989}""",
                ),
            ),
            decoded,
        )
    }

    @Test
    fun webViewJavascriptDispatchEscapesPayloadSafely() {
        val payload = "{\"payload_json\":\"line1\\nline2\\\"quote\\\"\"}\u2028"
        val expr = AndroidWebViewBridge.javascriptDispatchExpression(eventJson = payload)
        assertTrue(expr.startsWith("""if (typeof window.__vmuxDeviceReceive === "function") {"""))
        assertTrue(expr.contains("\\u2028"))
        assertFalse(expr.contains("\u2028"))
    }

    private fun expectWireError(expected: BridgeWireError, block: () -> Unit) {
        try {
            block()
            fail("expected $expected")
        } catch (actual: BridgeWireError) {
            assertEquals(expected, actual)
        }
    }
}
