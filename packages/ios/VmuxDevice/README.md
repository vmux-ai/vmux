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

    override func viewDidLoad() {
        super.viewDidLoad()

        backend = AppleVmuxDeviceBackend(presenterProvider: { [weak self] in self })
        bridge = VmuxDeviceBridge(backend: backend)
        webViewBridge = VmuxWebViewBridge(bridge: bridge)
        webViewBridge.attach(to: webView)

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

- Host → Native (`BridgeHostEnvelope`): `trigger_haptic`, `request_biometric_auth`, `share_content`, `scan_barcode`, `register_push`.
- Native → Host (`BridgeNativeEnvelope`): `safe_area_insets_updated`, `biometric_availability_updated`, `biometric_auth_completed`, `share_content_completed`, `barcode_scan_completed`, `push_token_received`, `push_message_received`.

## Testing

```bash
cd packages/ios/VmuxDevice
swift test
```
