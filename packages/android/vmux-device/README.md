# vmux-device (Android Kotlin Gradle Library)

Turnkey Android Kotlin Gradle module implementing the `vmux_page::bridge` native device protocol (`version = 1`) for Android `WebView` hosts.

Dual-licensed under **MIT OR Apache-2.0**.

## Installation (Gradle)

Include the module in your Android app's `settings.gradle.kts`:

```kotlin
include(":vmux-device")
project(":vmux-device").projectDir = file("path/to/packages/android/vmux-device")
```

And add the dependency in your app's `build.gradle.kts`:

```kotlin
dependencies {
    implementation(project(":vmux-device"))
}
```

## Quickstart (`WebView` + `AndroidVmuxDeviceBackend`)

```kotlin
import android.webkit.WebView
import androidx.fragment.app.FragmentActivity
import ai.vmux.device.AndroidVmuxDeviceBackend
import ai.vmux.device.AndroidWebViewBridge
import ai.vmux.device.VmuxDeviceBridge

class VmuxHostActivity : FragmentActivity() {
    private lateinit var bridge: VmuxDeviceBridge
    private lateinit var webViewBridge: AndroidWebViewBridge

    fun attachBridge(webView: WebView) {
        val backend = AndroidVmuxDeviceBackend(
            context = applicationContext,
            activityProvider = { this },
        )
        bridge = VmuxDeviceBridge(backend = backend)
        webViewBridge = AndroidWebViewBridge(bridge = bridge)
        webViewBridge.attach(webView)

        bridge.biometricAvailabilityUpdated(
            AndroidVmuxDeviceBackend.inspectBiometricAvailability(this),
        )
        bridge.networkReachabilityChanged(
            AndroidVmuxDeviceBackend.inspectNetworkReachability(this),
        )
    }
}
```

Inject `AndroidWebViewBridge.bootstrapScriptSource()` when the page loads so JS can call `window.__vmuxDeviceSend(json)` and receive native events on `window.__vmuxDeviceReceive(json)`.

## Protocol (`version = 1`)

- Host → Native (`BridgeHostEnvelope`): `trigger_haptic`, `request_biometric_auth`, `share_content`, `scan_barcode`, `register_push`, `request_permission`, `open_app_settings`, `update_system_bars`, `lock_orientation`, `set_keep_awake`.
- Native → Host (`BridgeNativeEnvelope`): `safe_area_insets_updated`, `biometric_availability_updated`, `biometric_auth_completed`, `share_content_completed`, `barcode_scan_completed`, `push_token_received`, `push_message_received`, `permission_status_changed`, `keyboard_metrics_changed`, `app_lifecycle_changed`, `network_reachability_changed`.

## Testing

```bash
cd packages/android/vmux-device
./gradlew testDebugUnitTest
```
