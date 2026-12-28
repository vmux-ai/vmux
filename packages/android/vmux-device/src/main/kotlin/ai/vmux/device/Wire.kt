package ai.vmux.device

const val BRIDGE_PROTOCOL_VERSION: Int = 1

sealed class BridgeWireError(message: String) : Exception(message) {
    data class InvalidJson(val reason: String) :
        BridgeWireError("invalid bridge JSON: $reason")

    data class UnsupportedVersion(val expected: Int, val actual: Int) :
        BridgeWireError("unsupported bridge protocol version $actual (expected $expected)")
}

enum class HapticStyle(val wireValue: String) {
    LIGHT("light"),
    MEDIUM("medium"),
    HEAVY("heavy"),
    SELECTION("selection"),
    SUCCESS("success"),
    WARNING("warning"),
    ERROR("error");

    companion object {
        fun fromWireValue(value: String): HapticStyle? =
            entries.firstOrNull { it.wireValue == value }
    }
}

enum class BiometricKind(val wireValue: String) {
    NONE("none"),
    FACE_ID("face_id"),
    TOUCH_ID("touch_id"),
    FINGERPRINT("fingerprint"),
    DEVICE_CREDENTIAL("device_credential");

    companion object {
        fun fromWireValue(value: String): BiometricKind? =
            entries.firstOrNull { it.wireValue == value }
    }
}

enum class BarcodeFormat(val wireValue: String) {
    QR("qr"),
    EAN13("ean13"),
    CODE128("code128"),
    PDF417("pdf417");

    companion object {
        fun fromWireValue(value: String): BarcodeFormat? =
            entries.firstOrNull { it.wireValue == value }
    }
}

enum class PermissionKind(val wireValue: String) {
    CAMERA("camera"),
    PHOTOS("photos"),
    MICROPHONE("microphone"),
    NOTIFICATIONS("notifications"),
    LOCATION("location");

    companion object {
        fun fromWireValue(value: String): PermissionKind? =
            entries.firstOrNull { it.wireValue == value }
    }
}

enum class PermissionStatus(val wireValue: String) {
    UNKNOWN("unknown"),
    GRANTED("granted"),
    DENIED("denied"),
    RESTRICTED("restricted");

    companion object {
        fun fromWireValue(value: String): PermissionStatus? =
            entries.firstOrNull { it.wireValue == value }
    }
}

enum class AppLifecycleState(val wireValue: String) {
    FOREGROUND("foreground"),
    INACTIVE("inactive"),
    BACKGROUND("background");

    companion object {
        fun fromWireValue(value: String): AppLifecycleState? =
            entries.firstOrNull { it.wireValue == value }
    }
}

enum class NetworkReachability(val wireValue: String) {
    UNKNOWN("unknown"),
    OFFLINE("offline"),
    WIFI("wifi"),
    CELLULAR("cellular"),
    ETHERNET("ethernet");

    companion object {
        fun fromWireValue(value: String): NetworkReachability? =
            entries.firstOrNull { it.wireValue == value }
    }
}

enum class SystemBarsStyle(val wireValue: String) {
    AUTO("auto"),
    LIGHT("light"),
    DARK("dark");

    companion object {
        fun fromWireValue(value: String): SystemBarsStyle? =
            entries.firstOrNull { it.wireValue == value }
    }
}

enum class ScreenOrientation(val wireValue: String) {
    AUTO("auto"),
    PORTRAIT("portrait"),
    LANDSCAPE("landscape");

    companion object {
        fun fromWireValue(value: String): ScreenOrientation? =
            entries.firstOrNull { it.wireValue == value }
    }
}

data class SoftKeyboardMetrics(
    val visible: Boolean = false,
    val height: Float = 0f,
    val animationDurationMs: Int = 0,
)

data class SafeAreaInsets(
    val top: Float = 0f,
    val right: Float = 0f,
    val bottom: Float = 0f,
    val left: Float = 0f,
)

data class BiometricAvailability(
    val kind: BiometricKind = BiometricKind.NONE,
    val enrolled: Boolean = false,
    val deviceCredentialAvailable: Boolean = false,
)

data class BridgeHostEnvelope(
    val version: Int = BRIDGE_PROTOCOL_VERSION,
    val command: BridgeHostCommand,
) {
    fun encodeJson(): String {
        if (version != BRIDGE_PROTOCOL_VERSION) {
            throw BridgeWireError.UnsupportedVersion(
                expected = BRIDGE_PROTOCOL_VERSION,
                actual = version,
            )
        }
        val writer = JsonWriter()
        writer.beginObject()
        writer.key("version").valueInt(version)
        writer.key("command")
        command.writeJson(writer)
        writer.endObject()
        return writer.toString()
    }

    companion object {
        fun decodeJson(raw: String): BridgeHostEnvelope {
            val root = BridgeJsonParser(raw).parseRootObject()
            val version = root.requireVersion()
            val commandObj = root.requireObject("command")
            val command = BridgeHostCommand.fromJsonObject(commandObj)
            return BridgeHostEnvelope(version = version, command = command)
        }
    }
}

sealed class BridgeHostCommand {
    data class TriggerHaptic(val style: HapticStyle) : BridgeHostCommand()

    data class RequestBiometricAuth(
        val requestId: Long,
        val reason: String,
        val allowDeviceCredential: Boolean,
    ) : BridgeHostCommand()

    data class ShareContent(
        val requestId: Long,
        val title: String?,
        val text: String?,
        val url: String?,
    ) : BridgeHostCommand()

    data class ScanBarcode(
        val requestId: Long,
        val formats: List<BarcodeFormat>,
    ) : BridgeHostCommand()

    data object RegisterPush : BridgeHostCommand()

    data class RequestPermission(
        val requestId: Long,
        val kind: PermissionKind,
    ) : BridgeHostCommand()

    data class OpenAppSettings(
        val requestId: Long,
    ) : BridgeHostCommand()

    data class UpdateSystemBars(
        val style: SystemBarsStyle,
        val translucent: Boolean,
    ) : BridgeHostCommand()

    data class LockOrientation(
        val orientation: ScreenOrientation,
    ) : BridgeHostCommand()

    data class SetKeepAwake(
        val enabled: Boolean,
    ) : BridgeHostCommand()

    internal fun writeJson(writer: JsonWriter) {
        writer.beginObject()
        when (this) {
            is TriggerHaptic -> {
                writer.key("type").valueString("trigger_haptic")
                writer.key("style").valueString(style.wireValue)
            }
            is RequestBiometricAuth -> {
                writer.key("type").valueString("request_biometric_auth")
                writer.key("request_id").valueNonNegativeLong(requestId, "request_id")
                writer.key("reason").valueString(reason)
                writer.key("allow_device_credential").valueBoolean(allowDeviceCredential)
            }
            is ShareContent -> {
                writer.key("type").valueString("share_content")
                writer.key("request_id").valueNonNegativeLong(requestId, "request_id")
                writer.key("title").valueNullableString(title)
                writer.key("text").valueNullableString(text)
                writer.key("url").valueNullableString(url)
            }
            is ScanBarcode -> {
                writer.key("type").valueString("scan_barcode")
                writer.key("request_id").valueNonNegativeLong(requestId, "request_id")
                writer.key("formats").beginArray()
                for (format in formats) {
                    writer.valueString(format.wireValue)
                }
                writer.endArray()
            }
            RegisterPush -> {
                writer.key("type").valueString("register_push")
            }
            is RequestPermission -> {
                writer.key("type").valueString("request_permission")
                writer.key("request_id").valueNonNegativeLong(requestId, "request_id")
                writer.key("kind").valueString(kind.wireValue)
            }
            is OpenAppSettings -> {
                writer.key("type").valueString("open_app_settings")
                writer.key("request_id").valueNonNegativeLong(requestId, "request_id")
            }
            is UpdateSystemBars -> {
                writer.key("type").valueString("update_system_bars")
                writer.key("style").valueString(style.wireValue)
                writer.key("translucent").valueBoolean(translucent)
            }
            is LockOrientation -> {
                writer.key("type").valueString("lock_orientation")
                writer.key("orientation").valueString(orientation.wireValue)
            }
            is SetKeepAwake -> {
                writer.key("type").valueString("set_keep_awake")
                writer.key("enabled").valueBoolean(enabled)
            }
        }
        writer.endObject()
    }

    internal companion object {
        fun fromJsonObject(obj: JsonObject): BridgeHostCommand {
            return when (val type = obj.requireString("type")) {
                "trigger_haptic" -> {
                    val rawStyle = obj.requireString("style")
                    val style = HapticStyle.fromWireValue(rawStyle)
                        ?: throw BridgeWireError.InvalidJson("unknown haptic style '$rawStyle'")
                    TriggerHaptic(style = style)
                }
                "request_biometric_auth" -> {
                    RequestBiometricAuth(
                        requestId = obj.requireNonNegativeLong("request_id"),
                        reason = obj.requireString("reason"),
                        allowDeviceCredential = obj.requireBoolean("allow_device_credential"),
                    )
                }
                "share_content" -> {
                    ShareContent(
                        requestId = obj.requireNonNegativeLong("request_id"),
                        title = obj.optionalString("title"),
                        text = obj.optionalString("text"),
                        url = obj.optionalString("url"),
                    )
                }
                "scan_barcode" -> {
                    val rawFormats = obj.requireArray("formats")
                    val formats = rawFormats.map { item ->
                        val str = (item as? JsonValue.Str)?.value
                            ?: throw BridgeWireError.InvalidJson("formats entries must be strings")
                        BarcodeFormat.fromWireValue(str)
                            ?: throw BridgeWireError.InvalidJson("unknown barcode format '$str'")
                    }
                    ScanBarcode(
                        requestId = obj.requireNonNegativeLong("request_id"),
                        formats = formats,
                    )
                }
                "register_push" -> RegisterPush
                "request_permission" -> {
                    val rawKind = obj.requireString("kind")
                    val kind = PermissionKind.fromWireValue(rawKind)
                        ?: throw BridgeWireError.InvalidJson("unknown permission kind '$rawKind'")
                    RequestPermission(
                        requestId = obj.requireNonNegativeLong("request_id"),
                        kind = kind,
                    )
                }
                "open_app_settings" -> {
                    OpenAppSettings(
                        requestId = obj.requireNonNegativeLong("request_id"),
                    )
                }
                "update_system_bars" -> {
                    val rawStyle = obj.requireString("style")
                    val style = SystemBarsStyle.fromWireValue(rawStyle)
                        ?: throw BridgeWireError.InvalidJson("unknown system bars style '$rawStyle'")
                    UpdateSystemBars(
                        style = style,
                        translucent = obj.requireBoolean("translucent"),
                    )
                }
                "lock_orientation" -> {
                    val rawOrientation = obj.requireString("orientation")
                    val orientation = ScreenOrientation.fromWireValue(rawOrientation)
                        ?: throw BridgeWireError.InvalidJson(
                            "unknown screen orientation '$rawOrientation'",
                        )
                    LockOrientation(orientation = orientation)
                }
                "set_keep_awake" -> {
                    SetKeepAwake(enabled = obj.requireBoolean("enabled"))
                }
                else -> throw BridgeWireError.InvalidJson("unknown host command type '$type'")
            }
        }
    }
}

data class BridgeNativeEnvelope(
    val version: Int = BRIDGE_PROTOCOL_VERSION,
    val event: BridgeNativeEvent,
) {
    fun encodeJson(): String {
        if (version != BRIDGE_PROTOCOL_VERSION) {
            throw BridgeWireError.UnsupportedVersion(
                expected = BRIDGE_PROTOCOL_VERSION,
                actual = version,
            )
        }
        val writer = JsonWriter()
        writer.beginObject()
        writer.key("version").valueInt(version)
        writer.key("event")
        event.writeJson(writer)
        writer.endObject()
        return writer.toString()
    }

    companion object {
        fun decodeJson(raw: String): BridgeNativeEnvelope {
            val root = BridgeJsonParser(raw).parseRootObject()
            val version = root.requireVersion()
            val eventObj = root.requireObject("event")
            val event = BridgeNativeEvent.fromJsonObject(eventObj)
            return BridgeNativeEnvelope(version = version, event = event)
        }
    }
}

sealed class BridgeNativeEvent {
    data class SafeAreaInsetsUpdated(
        val top: Float,
        val right: Float,
        val bottom: Float,
        val left: Float,
    ) : BridgeNativeEvent()

    data class BiometricAvailabilityUpdated(
        val kind: BiometricKind,
        val enrolled: Boolean,
        val deviceCredentialAvailable: Boolean,
    ) : BridgeNativeEvent()

    data class BiometricAuthCompleted(
        val requestId: Long,
        val authenticated: Boolean,
        val error: String?,
    ) : BridgeNativeEvent()

    data class ShareContentCompleted(
        val requestId: Long,
        val completed: Boolean,
        val error: String?,
    ) : BridgeNativeEvent()

    data class BarcodeScanCompleted(
        val requestId: Long,
        val value: String?,
        val format: BarcodeFormat?,
        val cancelled: Boolean,
        val error: String?,
    ) : BridgeNativeEvent()

    data class PushTokenReceived(val token: String) : BridgeNativeEvent()

    data class PushMessageReceived(
        val title: String?,
        val body: String?,
        val payloadJson: String,
    ) : BridgeNativeEvent()

    data class PermissionStatusChanged(
        val requestId: Long?,
        val kind: PermissionKind,
        val status: PermissionStatus,
    ) : BridgeNativeEvent()

    data class KeyboardMetricsChanged(
        val visible: Boolean,
        val height: Float,
        val animationDurationMs: Int,
    ) : BridgeNativeEvent()

    data class AppLifecycleChanged(
        val state: AppLifecycleState,
    ) : BridgeNativeEvent()

    data class NetworkReachabilityChanged(
        val reachability: NetworkReachability,
    ) : BridgeNativeEvent()

    internal fun writeJson(writer: JsonWriter) {
        writer.beginObject()
        when (this) {
            is SafeAreaInsetsUpdated -> {
                writer.key("type").valueString("safe_area_insets_updated")
                writer.key("top").valueFloat(top)
                writer.key("right").valueFloat(right)
                writer.key("bottom").valueFloat(bottom)
                writer.key("left").valueFloat(left)
            }
            is BiometricAvailabilityUpdated -> {
                writer.key("type").valueString("biometric_availability_updated")
                writer.key("kind").valueString(kind.wireValue)
                writer.key("enrolled").valueBoolean(enrolled)
                writer.key("device_credential_available").valueBoolean(deviceCredentialAvailable)
            }
            is BiometricAuthCompleted -> {
                writer.key("type").valueString("biometric_auth_completed")
                writer.key("request_id").valueNonNegativeLong(requestId, "request_id")
                writer.key("authenticated").valueBoolean(authenticated)
                writer.key("error").valueNullableString(error)
            }
            is ShareContentCompleted -> {
                writer.key("type").valueString("share_content_completed")
                writer.key("request_id").valueNonNegativeLong(requestId, "request_id")
                writer.key("completed").valueBoolean(completed)
                writer.key("error").valueNullableString(error)
            }
            is BarcodeScanCompleted -> {
                writer.key("type").valueString("barcode_scan_completed")
                writer.key("request_id").valueNonNegativeLong(requestId, "request_id")
                writer.key("value").valueNullableString(value)
                writer.key("format").valueNullableString(format?.wireValue)
                writer.key("cancelled").valueBoolean(cancelled)
                writer.key("error").valueNullableString(error)
            }
            is PushTokenReceived -> {
                writer.key("type").valueString("push_token_received")
                writer.key("token").valueString(token)
            }
            is PushMessageReceived -> {
                writer.key("type").valueString("push_message_received")
                writer.key("title").valueNullableString(title)
                writer.key("body").valueNullableString(body)
                writer.key("payload_json").valueString(payloadJson)
            }
            is PermissionStatusChanged -> {
                writer.key("type").valueString("permission_status_changed")
                writer.key("request_id").valueNullableNonNegativeLong(requestId, "request_id")
                writer.key("kind").valueString(kind.wireValue)
                writer.key("status").valueString(status.wireValue)
            }
            is KeyboardMetricsChanged -> {
                writer.key("type").valueString("keyboard_metrics_changed")
                writer.key("visible").valueBoolean(visible)
                writer.key("height").valueFloat(height)
                writer.key("animation_duration_ms")
                    .valueNonNegativeInt(animationDurationMs, "animation_duration_ms")
            }
            is AppLifecycleChanged -> {
                writer.key("type").valueString("app_lifecycle_changed")
                writer.key("state").valueString(state.wireValue)
            }
            is NetworkReachabilityChanged -> {
                writer.key("type").valueString("network_reachability_changed")
                writer.key("reachability").valueString(reachability.wireValue)
            }
        }
        writer.endObject()
    }

    internal companion object {
        fun fromJsonObject(obj: JsonObject): BridgeNativeEvent {
            return when (val type = obj.requireString("type")) {
                "safe_area_insets_updated" -> {
                    SafeAreaInsetsUpdated(
                        top = obj.requireFloat("top"),
                        right = obj.requireFloat("right"),
                        bottom = obj.requireFloat("bottom"),
                        left = obj.requireFloat("left"),
                    )
                }
                "biometric_availability_updated" -> {
                    val rawKind = obj.requireString("kind")
                    val kind = BiometricKind.fromWireValue(rawKind)
                        ?: throw BridgeWireError.InvalidJson("unknown biometric kind '$rawKind'")
                    BiometricAvailabilityUpdated(
                        kind = kind,
                        enrolled = obj.requireBoolean("enrolled"),
                        deviceCredentialAvailable = obj.requireBoolean("device_credential_available"),
                    )
                }
                "biometric_auth_completed" -> {
                    BiometricAuthCompleted(
                        requestId = obj.requireNonNegativeLong("request_id"),
                        authenticated = obj.requireBoolean("authenticated"),
                        error = obj.optionalString("error"),
                    )
                }
                "share_content_completed" -> {
                    ShareContentCompleted(
                        requestId = obj.requireNonNegativeLong("request_id"),
                        completed = obj.requireBoolean("completed"),
                        error = obj.optionalString("error"),
                    )
                }
                "barcode_scan_completed" -> {
                    val rawFormat = obj.optionalString("format")
                    val format = if (rawFormat == null) {
                        null
                    } else {
                        BarcodeFormat.fromWireValue(rawFormat)
                            ?: throw BridgeWireError.InvalidJson("unknown barcode format '$rawFormat'")
                    }
                    BarcodeScanCompleted(
                        requestId = obj.requireNonNegativeLong("request_id"),
                        value = obj.optionalString("value"),
                        format = format,
                        cancelled = obj.requireBoolean("cancelled"),
                        error = obj.optionalString("error"),
                    )
                }
                "push_token_received" -> {
                    PushTokenReceived(token = obj.requireString("token"))
                }
                "push_message_received" -> {
                    PushMessageReceived(
                        title = obj.optionalString("title"),
                        body = obj.optionalString("body"),
                        payloadJson = obj.requireString("payload_json"),
                    )
                }
                "permission_status_changed" -> {
                    val rawKind = obj.requireString("kind")
                    val kind = PermissionKind.fromWireValue(rawKind)
                        ?: throw BridgeWireError.InvalidJson("unknown permission kind '$rawKind'")
                    val rawStatus = obj.requireString("status")
                    val status = PermissionStatus.fromWireValue(rawStatus)
                        ?: throw BridgeWireError.InvalidJson(
                            "unknown permission status '$rawStatus'",
                        )
                    PermissionStatusChanged(
                        requestId = obj.optionalNonNegativeLong("request_id"),
                        kind = kind,
                        status = status,
                    )
                }
                "keyboard_metrics_changed" -> {
                    KeyboardMetricsChanged(
                        visible = obj.requireBoolean("visible"),
                        height = obj.requireFloat("height"),
                        animationDurationMs = obj.requireNonNegativeInt("animation_duration_ms"),
                    )
                }
                "app_lifecycle_changed" -> {
                    val rawState = obj.requireString("state")
                    val state = AppLifecycleState.fromWireValue(rawState)
                        ?: throw BridgeWireError.InvalidJson(
                            "unknown app lifecycle state '$rawState'",
                        )
                    AppLifecycleChanged(state = state)
                }
                "network_reachability_changed" -> {
                    val rawReachability = obj.requireString("reachability")
                    val reachability = NetworkReachability.fromWireValue(rawReachability)
                        ?: throw BridgeWireError.InvalidJson(
                            "unknown network reachability '$rawReachability'",
                        )
                    NetworkReachabilityChanged(reachability = reachability)
                }
                else -> throw BridgeWireError.InvalidJson("unknown native event type '$type'")
            }
        }
    }
}

internal sealed class JsonValue {
    data class Obj(val fields: Map<String, JsonValue>) : JsonValue()
    data class Arr(val items: List<JsonValue>) : JsonValue()
    data class Str(val value: String) : JsonValue()
    data class Num(val raw: String) : JsonValue()
    data class Bool(val value: Boolean) : JsonValue()
    data object Null : JsonValue()
}

internal class JsonObject(private val fields: Map<String, JsonValue>) {
    fun requireVersion(): Int {
        val value = fields["version"]
            ?: throw BridgeWireError.InvalidJson("missing field 'version'")
        val num = (value as? JsonValue.Num)?.raw
            ?: throw BridgeWireError.InvalidJson("field 'version' must be an integer")
        val parsed = num.toIntOrNull()
            ?: throw BridgeWireError.InvalidJson("field 'version' must be a 32-bit integer")
        if (parsed < 0) {
            throw BridgeWireError.InvalidJson("field 'version' must be non-negative")
        }
        if (parsed != BRIDGE_PROTOCOL_VERSION) {
            throw BridgeWireError.UnsupportedVersion(
                expected = BRIDGE_PROTOCOL_VERSION,
                actual = parsed,
            )
        }
        return parsed
    }

    fun requireObject(name: String): JsonObject {
        val value = fields[name]
            ?: throw BridgeWireError.InvalidJson("missing field '$name'")
        val obj = value as? JsonValue.Obj
            ?: throw BridgeWireError.InvalidJson("field '$name' must be an object")
        return JsonObject(obj.fields)
    }

    fun requireArray(name: String): List<JsonValue> {
        val value = fields[name]
            ?: throw BridgeWireError.InvalidJson("missing field '$name'")
        val arr = value as? JsonValue.Arr
            ?: throw BridgeWireError.InvalidJson("field '$name' must be an array")
        return arr.items
    }

    fun requireString(name: String): String {
        val value = fields[name]
            ?: throw BridgeWireError.InvalidJson("missing field '$name'")
        val str = value as? JsonValue.Str
            ?: throw BridgeWireError.InvalidJson("field '$name' must be a string")
        return str.value
    }

    fun optionalString(name: String): String? {
        return when (val value = fields[name]) {
            null, JsonValue.Null -> null
            is JsonValue.Str -> value.value
            else -> throw BridgeWireError.InvalidJson("field '$name' must be a string or null")
        }
    }

    fun requireBoolean(name: String): Boolean {
        val value = fields[name]
            ?: throw BridgeWireError.InvalidJson("missing field '$name'")
        val bool = value as? JsonValue.Bool
            ?: throw BridgeWireError.InvalidJson("field '$name' must be a boolean")
        return bool.value
    }

    fun requireNonNegativeLong(name: String): Long {
        val value = fields[name]
            ?: throw BridgeWireError.InvalidJson("missing field '$name'")
        val num = (value as? JsonValue.Num)?.raw
            ?: throw BridgeWireError.InvalidJson("field '$name' must be an integer")
        val parsed = num.toLongOrNull()
            ?: throw BridgeWireError.InvalidJson("field '$name' must be a 64-bit integer")
        if (parsed < 0L) {
            throw BridgeWireError.InvalidJson("field '$name' must be non-negative")
        }
        return parsed
    }

    fun optionalNonNegativeLong(name: String): Long? {
        return when (val value = fields[name]) {
            null, JsonValue.Null -> null
            is JsonValue.Num -> {
                val parsed = value.raw.toLongOrNull()
                    ?: throw BridgeWireError.InvalidJson("field '$name' must be a 64-bit integer")
                if (parsed < 0L) {
                    throw BridgeWireError.InvalidJson("field '$name' must be non-negative")
                }
                parsed
            }
            else -> throw BridgeWireError.InvalidJson("field '$name' must be an integer or null")
        }
    }

    fun requireNonNegativeInt(name: String): Int {
        val value = fields[name]
            ?: throw BridgeWireError.InvalidJson("missing field '$name'")
        val num = (value as? JsonValue.Num)?.raw
            ?: throw BridgeWireError.InvalidJson("field '$name' must be an integer")
        val parsed = num.toIntOrNull()
            ?: throw BridgeWireError.InvalidJson("field '$name' must be a 32-bit integer")
        if (parsed < 0) {
            throw BridgeWireError.InvalidJson("field '$name' must be non-negative")
        }
        return parsed
    }

    fun requireFloat(name: String): Float {
        val value = fields[name]
            ?: throw BridgeWireError.InvalidJson("missing field '$name'")
        val num = (value as? JsonValue.Num)?.raw
            ?: throw BridgeWireError.InvalidJson("field '$name' must be a number")
        val parsed = num.toFloatOrNull()
            ?: throw BridgeWireError.InvalidJson("field '$name' is not a valid float")
        if (!parsed.isFinite()) {
            throw BridgeWireError.InvalidJson("field '$name' must be finite")
        }
        return parsed
    }
}

internal class JsonWriter {
    private val out = StringBuilder()
    private val stack = ArrayList<ContainerState>()
    private var expectingValueAfterKey = false

    private enum class Kind { OBJECT, ARRAY }
    private class ContainerState(val kind: Kind, var count: Int = 0)

    fun beginObject(): JsonWriter {
        beforeValue()
        out.append('{')
        stack.add(ContainerState(Kind.OBJECT))
        return this
    }

    fun endObject(): JsonWriter {
        if (stack.isEmpty() || stack.last().kind != Kind.OBJECT) {
            throw BridgeWireError.InvalidJson("mismatched endObject")
        }
        stack.removeAt(stack.lastIndex)
        out.append('}')
        return this
    }

    fun beginArray(): JsonWriter {
        beforeValue()
        out.append('[')
        stack.add(ContainerState(Kind.ARRAY))
        return this
    }

    fun endArray(): JsonWriter {
        if (stack.isEmpty() || stack.last().kind != Kind.ARRAY) {
            throw BridgeWireError.InvalidJson("mismatched endArray")
        }
        stack.removeAt(stack.lastIndex)
        out.append(']')
        return this
    }

    fun key(name: String): JsonWriter {
        val current = stack.lastOrNull()
            ?: throw BridgeWireError.InvalidJson("key outside object")
        if (current.kind != Kind.OBJECT) {
            throw BridgeWireError.InvalidJson("key outside object")
        }
        if (current.count > 0) {
            out.append(',')
        }
        current.count += 1
        appendEscapedString(name)
        out.append(':')
        expectingValueAfterKey = true
        return this
    }

    fun valueString(value: String): JsonWriter {
        beforeValue()
        appendEscapedString(value)
        return this
    }

    fun valueNullableString(value: String?): JsonWriter {
        if (value == null) {
            beforeValue()
            out.append("null")
            return this
        }
        return valueString(value)
    }

    fun valueInt(value: Int): JsonWriter {
        beforeValue()
        out.append(value)
        return this
    }

    fun valueNonNegativeLong(value: Long, fieldName: String): JsonWriter {
        if (value < 0L) {
            throw BridgeWireError.InvalidJson("field '$fieldName' must be non-negative")
        }
        beforeValue()
        out.append(value)
        return this
    }

    fun valueNullableNonNegativeLong(value: Long?, fieldName: String): JsonWriter {
        if (value == null) {
            beforeValue()
            out.append("null")
            return this
        }
        return valueNonNegativeLong(value, fieldName)
    }

    fun valueNonNegativeInt(value: Int, fieldName: String): JsonWriter {
        if (value < 0) {
            throw BridgeWireError.InvalidJson("field '$fieldName' must be non-negative")
        }
        beforeValue()
        out.append(value)
        return this
    }

    fun valueFloat(value: Float): JsonWriter {
        if (!value.isFinite()) {
            throw BridgeWireError.InvalidJson("non-finite float cannot be encoded in JSON")
        }
        beforeValue()
        out.append(value.toString())
        return this
    }

    fun valueBoolean(value: Boolean): JsonWriter {
        beforeValue()
        out.append(if (value) "true" else "false")
        return this
    }

    override fun toString(): String = out.toString()

    private fun beforeValue() {
        if (expectingValueAfterKey) {
            expectingValueAfterKey = false
            return
        }
        val current = stack.lastOrNull() ?: return
        if (current.kind == Kind.ARRAY) {
            if (current.count > 0) {
                out.append(',')
            }
            current.count += 1
        }
    }

    private fun appendEscapedString(value: String) {
        out.append('"')
        for (ch in value) {
            when (ch) {
                '"' -> out.append("\\\"")
                '\\' -> out.append("\\\\")
                '\b' -> out.append("\\b")
                '\u000C' -> out.append("\\f")
                '\n' -> out.append("\\n")
                '\r' -> out.append("\\r")
                '\t' -> out.append("\\t")
                else -> {
                    val code = ch.code
                    if (code < 0x20) {
                        out.append("\\u")
                        out.append(code.toString(16).padStart(4, '0'))
                    } else {
                        out.append(ch)
                    }
                }
            }
        }
        out.append('"')
    }
}

internal class BridgeJsonParser(private val input: String) {
    private var index: Int = 0

    fun parseRootObject(): JsonObject {
        skipWhitespace()
        val value = parseValue()
        skipWhitespace()
        if (index != input.length) {
            throw BridgeWireError.InvalidJson("unexpected trailing character at index $index")
        }
        val obj = value as? JsonValue.Obj
            ?: throw BridgeWireError.InvalidJson("expected JSON object at root")
        return JsonObject(obj.fields)
    }

    private fun parseValue(): JsonValue {
        skipWhitespace()
        if (index >= input.length) {
            throw BridgeWireError.InvalidJson("unexpected end of JSON input")
        }
        return when (input[index]) {
            '{' -> parseObject()
            '[' -> parseArray()
            '"' -> JsonValue.Str(parseString())
            't' -> parseLiteral("true", JsonValue.Bool(true))
            'f' -> parseLiteral("false", JsonValue.Bool(false))
            'n' -> parseLiteral("null", JsonValue.Null)
            '-', in '0'..'9' -> parseNumber()
            else -> throw BridgeWireError.InvalidJson(
                "unexpected character '${input[index]}' at index $index",
            )
        }
    }

    private fun parseObject(): JsonValue.Obj {
        expectChar('{')
        skipWhitespace()
        val fields = LinkedHashMap<String, JsonValue>()
        if (peekChar() == '}') {
            index += 1
            return JsonValue.Obj(fields)
        }
        while (true) {
            skipWhitespace()
            if (peekChar() != '"') {
                throw BridgeWireError.InvalidJson("expected string key at index $index")
            }
            val key = parseString()
            skipWhitespace()
            expectChar(':')
            val value = parseValue()
            fields[key] = value
            skipWhitespace()
            when (peekChar()) {
                ',' -> index += 1
                '}' -> {
                    index += 1
                    return JsonValue.Obj(fields)
                }
                else -> throw BridgeWireError.InvalidJson("expected ',' or '}' at index $index")
            }
        }
    }

    private fun parseArray(): JsonValue.Arr {
        expectChar('[')
        skipWhitespace()
        val items = ArrayList<JsonValue>()
        if (peekChar() == ']') {
            index += 1
            return JsonValue.Arr(items)
        }
        while (true) {
            items.add(parseValue())
            skipWhitespace()
            when (peekChar()) {
                ',' -> index += 1
                ']' -> {
                    index += 1
                    return JsonValue.Arr(items)
                }
                else -> throw BridgeWireError.InvalidJson("expected ',' or ']' at index $index")
            }
        }
    }

    private fun parseString(): String {
        expectChar('"')
        val sb = StringBuilder()
        while (index < input.length) {
            val ch = input[index]
            index += 1
            when (ch) {
                '"' -> return sb.toString()
                '\\' -> {
                    if (index >= input.length) {
                        throw BridgeWireError.InvalidJson("unterminated escape sequence")
                    }
                    val esc = input[index]
                    index += 1
                    when (esc) {
                        '"' -> sb.append('"')
                        '\\' -> sb.append('\\')
                        '/' -> sb.append('/')
                        'b' -> sb.append('\b')
                        'f' -> sb.append('\u000C')
                        'n' -> sb.append('\n')
                        'r' -> sb.append('\r')
                        't' -> sb.append('\t')
                        'u' -> {
                            if (index + 4 > input.length) {
                                throw BridgeWireError.InvalidJson("incomplete unicode escape")
                            }
                            val hex = input.substring(index, index + 4)
                            val code = hex.toIntOrNull(16)
                                ?: throw BridgeWireError.InvalidJson("invalid unicode escape '\\u$hex'")
                            index += 4
                            sb.append(code.toChar())
                        }
                        else -> throw BridgeWireError.InvalidJson("invalid escape '\\$esc'")
                    }
                }
                else -> {
                    if (ch.code < 0x20) {
                        throw BridgeWireError.InvalidJson("unescaped control character in string")
                    }
                    sb.append(ch)
                }
            }
        }
        throw BridgeWireError.InvalidJson("unterminated string")
    }

    private fun parseNumber(): JsonValue.Num {
        val start = index
        if (peekChar() == '-') {
            index += 1
        }
        val firstDigit = peekChar()
            ?: throw BridgeWireError.InvalidJson("unexpected end of number")
        when {
            firstDigit == '0' -> index += 1
            firstDigit in '1'..'9' -> {
                index += 1
                while (peekChar()?.isDigit() == true) {
                    index += 1
                }
            }
            else -> throw BridgeWireError.InvalidJson("invalid number at index $start")
        }
        if (peekChar() == '.') {
            index += 1
            if (peekChar()?.isDigit() != true) {
                throw BridgeWireError.InvalidJson("expected digit after decimal point")
            }
            while (peekChar()?.isDigit() == true) {
                index += 1
            }
        }
        val exp = peekChar()
        if (exp == 'e' || exp == 'E') {
            index += 1
            val sign = peekChar()
            if (sign == '+' || sign == '-') {
                index += 1
            }
            if (peekChar()?.isDigit() != true) {
                throw BridgeWireError.InvalidJson("expected digit in exponent")
            }
            while (peekChar()?.isDigit() == true) {
                index += 1
            }
        }
        return JsonValue.Num(input.substring(start, index))
    }

    private fun parseLiteral(expected: String, result: JsonValue): JsonValue {
        if (!input.startsWith(expected, index)) {
            throw BridgeWireError.InvalidJson("expected '$expected' at index $index")
        }
        index += expected.length
        return result
    }

    private fun expectChar(expected: Char) {
        if (index >= input.length || input[index] != expected) {
            throw BridgeWireError.InvalidJson("expected '$expected' at index $index")
        }
        index += 1
    }

    private fun peekChar(): Char? = if (index < input.length) input[index] else null

    private fun skipWhitespace() {
        while (index < input.length) {
            when (input[index]) {
                ' ', '\t', '\r', '\n' -> index += 1
                else -> return
            }
        }
    }
}
