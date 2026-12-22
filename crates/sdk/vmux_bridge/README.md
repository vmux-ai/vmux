# `vmux_bridge`

Pure Data-Oriented Bevy ECS plugin defining the unified Mobile Native Plugin Bridge ABI for iOS (Swift) and Android (Kotlin/JNI).

Part of the [Vmux Framework](https://vmux.ai/docs/framework) pure-Rust Bevy ECS + Dioxus application SDK.

## Capabilities

- **Safe-Area Insets**: `SafeAreaInsets` resource and `SafeAreaInsetsUpdated` message/event.
- **Haptics**: `HapticStyle` and `TriggerHapticRequest`.
- **Biometrics**: `BiometricKind`, `BiometricAvailability`, `RequestBiometricAuthRequest`, and `BiometricAuthCompleted`.
- **Native Share Sheet**: `ShareContentRequest` and `ShareContentCompleted`.
- **Camera / Barcode Scanning**: `BarcodeFormat`, `BarcodeScanRequest`, and `BarcodeScanCompleted`.
- **Push Notifications**: `PushRegistrationState`, `RegisterPushRequest`, `PushTokenReceived`, and `PushMessageReceived`.
- **Versioned Wire JSON Protocol**: `BridgeHostEnvelope` and `BridgeNativeEnvelope` with `TryFrom<&str>` and `TryFrom<&Envelope> for String` codecs shared across iOS Swift and Android Kotlin/JNI shims.
- **Deterministic Test Backends**: `BridgeBackend::Native`, `BridgeBackend::Recorded`, and `BridgeBackend::Scripted` with `BridgeRecorder` and `BridgeScript` resources for headless Bevy ECS tests.

## License

Dual-licensed under `MIT OR Apache-2.0`.
