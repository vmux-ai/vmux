package ai.vmux.device

import android.webkit.JavascriptInterface
import android.webkit.WebView

class VmuxDeviceBridge(
    val backend: VmuxDeviceBackend,
    onNativeEventJson: ((String) -> Unit)? = null,
) {
    @Volatile
    var onNativeEventJson: ((String) -> Unit)? = onNativeEventJson

    fun handleHostMessage(json: String) {
        val envelope = BridgeHostEnvelope.decodeJson(json)
        handle(envelope.command)
    }

    fun handle(command: BridgeHostCommand) {
        when (command) {
            is BridgeHostCommand.TriggerHaptic -> {
                backend.triggerHaptic(command.style)
            }
            is BridgeHostCommand.RequestBiometricAuth -> {
                backend.requestBiometricAuth(
                    requestId = command.requestId,
                    reason = command.reason,
                    allowDeviceCredential = command.allowDeviceCredential,
                ) { result ->
                    emit(
                        BridgeNativeEvent.BiometricAuthCompleted(
                            requestId = command.requestId,
                            authenticated = result.authenticated,
                            error = result.error,
                        ),
                    )
                }
            }
            is BridgeHostCommand.ShareContent -> {
                backend.shareContent(
                    requestId = command.requestId,
                    title = command.title,
                    text = command.text,
                    url = command.url,
                ) { result ->
                    emit(
                        BridgeNativeEvent.ShareContentCompleted(
                            requestId = command.requestId,
                            completed = result.completed,
                            error = result.error,
                        ),
                    )
                }
            }
            is BridgeHostCommand.ScanBarcode -> {
                backend.scanBarcode(
                    requestId = command.requestId,
                    formats = command.formats,
                ) { result ->
                    emit(
                        BridgeNativeEvent.BarcodeScanCompleted(
                            requestId = command.requestId,
                            value = result.value,
                            format = result.format,
                            cancelled = result.cancelled,
                            error = result.error,
                        ),
                    )
                }
            }
            BridgeHostCommand.RegisterPush -> {
                backend.registerPush { token ->
                    if (!token.isNullOrEmpty()) {
                        emit(BridgeNativeEvent.PushTokenReceived(token = token))
                    }
                }
            }
            is BridgeHostCommand.RequestPermission -> {
                backend.requestPermission(
                    requestId = command.requestId,
                    kind = command.kind,
                ) { status ->
                    emit(
                        BridgeNativeEvent.PermissionStatusChanged(
                            requestId = command.requestId,
                            kind = command.kind,
                            status = status,
                        ),
                    )
                }
            }
            is BridgeHostCommand.OpenAppSettings -> {
                backend.openAppSettings(requestId = command.requestId)
            }
            is BridgeHostCommand.UpdateSystemBars -> {
                backend.updateSystemBars(
                    style = command.style,
                    translucent = command.translucent,
                )
            }
            is BridgeHostCommand.LockOrientation -> {
                backend.lockOrientation(orientation = command.orientation)
            }
            is BridgeHostCommand.SetKeepAwake -> {
                backend.setKeepAwake(enabled = command.enabled)
            }
        }
    }

    fun emit(event: BridgeNativeEvent): String {
        val json = BridgeNativeEnvelope(event = event).encodeJson()
        onNativeEventJson?.invoke(json)
        return json
    }

    fun safeAreaUpdated(top: Float, right: Float, bottom: Float, left: Float): String =
        emit(
            BridgeNativeEvent.SafeAreaInsetsUpdated(
                top = top,
                right = right,
                bottom = bottom,
                left = left,
            ),
        )

    fun safeAreaUpdated(insets: SafeAreaInsets): String =
        safeAreaUpdated(
            top = insets.top,
            right = insets.right,
            bottom = insets.bottom,
            left = insets.left,
        )

    fun biometricAvailabilityUpdated(
        kind: BiometricKind,
        enrolled: Boolean,
        deviceCredentialAvailable: Boolean,
    ): String =
        emit(
            BridgeNativeEvent.BiometricAvailabilityUpdated(
                kind = kind,
                enrolled = enrolled,
                deviceCredentialAvailable = deviceCredentialAvailable,
            ),
        )

    fun biometricAvailabilityUpdated(availability: BiometricAvailability): String =
        biometricAvailabilityUpdated(
            kind = availability.kind,
            enrolled = availability.enrolled,
            deviceCredentialAvailable = availability.deviceCredentialAvailable,
        )

    fun pushTokenReceived(token: String): String =
        emit(BridgeNativeEvent.PushTokenReceived(token = token))

    fun pushMessageReceived(
        title: String?,
        body: String?,
        payloadJson: String,
    ): String =
        emit(
            BridgeNativeEvent.PushMessageReceived(
                title = title,
                body = body,
                payloadJson = payloadJson,
            ),
        )

    fun permissionStatusChanged(
        kind: PermissionKind,
        status: PermissionStatus,
        requestId: Long? = null,
    ): String =
        emit(
            BridgeNativeEvent.PermissionStatusChanged(
                requestId = requestId,
                kind = kind,
                status = status,
            ),
        )

    fun keyboardMetricsChanged(
        visible: Boolean,
        height: Float,
        animationDurationMs: Int,
    ): String =
        emit(
            BridgeNativeEvent.KeyboardMetricsChanged(
                visible = visible,
                height = height,
                animationDurationMs = animationDurationMs,
            ),
        )

    fun keyboardMetricsChanged(metrics: SoftKeyboardMetrics): String =
        keyboardMetricsChanged(
            visible = metrics.visible,
            height = metrics.height,
            animationDurationMs = metrics.animationDurationMs,
        )

    fun appLifecycleChanged(state: AppLifecycleState): String =
        emit(BridgeNativeEvent.AppLifecycleChanged(state = state))

    fun networkReachabilityChanged(reachability: NetworkReachability): String =
        emit(BridgeNativeEvent.NetworkReachabilityChanged(reachability = reachability))
}

class AndroidWebViewBridge(
    val bridge: VmuxDeviceBridge,
    val jsInterfaceName: String = DEFAULT_JS_INTERFACE_NAME,
    val jsReceiver: String = DEFAULT_JS_RECEIVER,
    var onDecodeError: ((Throwable) -> Unit)? = null,
) {
    @Volatile
    private var attachedWebView: WebView? = null

    init {
        bridge.onNativeEventJson = { eventJson ->
            deliverNativeEventToWebView(eventJson)
        }
    }

    fun attach(webView: WebView) {
        attachedWebView = webView
        webView.addJavascriptInterface(this, jsInterfaceName)
    }

    fun detach(webView: WebView) {
        webView.removeJavascriptInterface(jsInterfaceName)
        if (attachedWebView === webView) {
            attachedWebView = null
        }
    }

    @JavascriptInterface
    fun postMessage(json: String) {
        try {
            bridge.handleHostMessage(json)
        } catch (error: Throwable) {
            onDecodeError?.invoke(error)
        }
    }

    private fun deliverNativeEventToWebView(eventJson: String) {
        val webView = attachedWebView ?: return
        val script = javascriptDispatchExpression(receiver = jsReceiver, eventJson = eventJson)
        webView.post {
            webView.evaluateJavascript(script, null)
        }
    }

    companion object {
        const val DEFAULT_JS_INTERFACE_NAME: String = "VmuxDeviceAndroid"
        const val DEFAULT_JS_RECEIVER: String = "window.__vmuxDeviceReceive"
        const val DEFAULT_JS_SENDER: String = "window.__vmuxDeviceSend"

        fun bootstrapScriptSource(
            jsInterfaceName: String = DEFAULT_JS_INTERFACE_NAME,
            jsSender: String = DEFAULT_JS_SENDER,
        ): String {
            val escapedName = encodeJsStringLiteral(jsInterfaceName)
            return """
                (function() {
                  $jsSender = function(payload) {
                    var json = typeof payload === "string" ? payload : JSON.stringify(payload);
                    var host = window[$escapedName];
                    if (host && typeof host.postMessage === "function") {
                      host.postMessage(json);
                    }
                  };
                })();
            """.trimIndent()
        }

        fun javascriptDispatchExpression(
            receiver: String = DEFAULT_JS_RECEIVER,
            eventJson: String,
        ): String {
            val literal = encodeJsStringLiteral(eventJson)
            return "if (typeof $receiver === \"function\") { $receiver($literal); }"
        }

        fun encodeJsStringLiteral(value: String): String {
            val sb = StringBuilder(value.length + 2)
            sb.append('"')
            for (ch in value) {
                when (ch) {
                    '"' -> sb.append("\\\"")
                    '\\' -> sb.append("\\\\")
                    '\b' -> sb.append("\\b")
                    '\u000C' -> sb.append("\\f")
                    '\n' -> sb.append("\\n")
                    '\r' -> sb.append("\\r")
                    '\t' -> sb.append("\\t")
                    '\u2028' -> sb.append("\\u2028")
                    '\u2029' -> sb.append("\\u2029")
                    else -> {
                        val code = ch.code
                        if (code < 0x20) {
                            sb.append("\\u")
                            sb.append(code.toString(16).padStart(4, '0'))
                        } else {
                            sb.append(ch)
                        }
                    }
                }
            }
            sb.append('"')
            return sb.toString()
        }
    }
}
