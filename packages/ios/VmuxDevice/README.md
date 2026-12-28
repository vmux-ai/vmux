# VmuxDevice (iOS / Apple Swift Package)

Turnkey SwiftPM package implementing the `vmux_page::bridge` native device protocol (`version = 1`) for iOS `WKWebView` hosts.

Dual-licensed under **MIT OR Apache-2.0**.

## Installation (SwiftPM)

Add `VmuxDevice` to your `Package.swift` or Xcode project:

```swift
dependencies: [
    .package(path: "packages/ios/VmuxDevice"),
]
```

## Quickstart (`WKWebView` + `AppleVmuxDeviceBackend`)

```swift
import UIKit
import WebKit
import VmuxDevice

final class VmuxHostViewController: UIViewController {
    private let webView = WKWebView(frame: .zero, configuration: WKWebViewConfiguration())
    private var backend: AppleVmuxDeviceBackend!
    private var bridge: VmuxDeviceBridge!
    private var webViewBridge: VmuxWebViewBridge!
    private var deviceObserver: AppleDeviceEventObserver!

    override var preferredStatusBarStyle: UIStatusBarStyle {
        backend?.preferredStatusBarStyle ?? .default
    }

    override var supportedInterfaceOrientations: UIInterfaceOrientationMask {
        backend?.supportedInterfaceOrientations ?? .all
    }

    override func viewDidLoad() {
        super.viewDidLoad()

        backend = AppleVmuxDeviceBackend(presenterProvider: { [weak self] in self })
        bridge = VmuxDeviceBridge(backend: backend)
        webViewBridge = VmuxWebViewBridge(bridge: bridge)
        webViewBridge.attach(to: webView)

        deviceObserver = AppleDeviceEventObserver(bridge: bridge)
        deviceObserver.start()

        _ = try? bridge.biometricAvailabilityUpdated(
            AppleBiometricInspector.currentAvailability()
        )
    }

    override func viewSafeAreaInsetsDidChange() {
        super.viewSafeAreaInsetsDidChange()
        _ = try? bridge.safeAreaUpdated(AppleVmuxDeviceBackend.safeAreaInsets(for: view))
    }

    func didRegisterForRemoteNotifications(deviceToken: Data) {
        backend.deliverDeviceToken(deviceToken)
    }
}
```

## Protocol (`version = 1`)

- Host → Native (`BridgeHostEnvelope`): `trigger_haptic`, `request_biometric_auth`, `share_content`, `scan_barcode`, `register_push`, `request_permission`, `open_app_settings`, `update_system_bars`, `lock_orientation`, `set_keep_awake`.
- Native → Host (`BridgeNativeEnvelope`): `safe_area_insets_updated`, `biometric_availability_updated`, `biometric_auth_completed`, `share_content_completed`, `barcode_scan_completed`, `push_token_received`, `push_message_received`, `permission_status_changed`, `keyboard_metrics_changed`, `app_lifecycle_changed`, `network_reachability_changed`.

## Testing

```bash
cd packages/ios/VmuxDevice
swift test
```
