package ai.vmux.device

data class BiometricAuthResult(
    val authenticated: Boolean,
    val error: String? = null,
)

data class ShareContentResult(
    val completed: Boolean,
    val error: String? = null,
)

data class BarcodeScanResult(
    val value: String? = null,
    val format: BarcodeFormat? = null,
    val cancelled: Boolean = false,
    val error: String? = null,
)

interface VmuxDeviceBackend {
    fun triggerHaptic(style: HapticStyle)

    fun requestBiometricAuth(
        requestId: Long,
        reason: String,
        allowDeviceCredential: Boolean,
        completion: (BiometricAuthResult) -> Unit,
    )

    fun shareContent(
        requestId: Long,
        title: String?,
        text: String?,
        url: String?,
        completion: (ShareContentResult) -> Unit,
    )

    fun scanBarcode(
        requestId: Long,
        formats: List<BarcodeFormat>,
        completion: (BarcodeScanResult) -> Unit,
    )

    fun registerPush(completion: (String?) -> Unit)

    fun requestPermission(
        requestId: Long,
        kind: PermissionKind,
        completion: (PermissionStatus) -> Unit,
    )

    fun openAppSettings(requestId: Long)

    fun updateSystemBars(style: SystemBarsStyle, translucent: Boolean)

    fun lockOrientation(orientation: ScreenOrientation)

    fun setKeepAwake(enabled: Boolean)
}

class MockVmuxDeviceBackend(
    var defaultBiometricResult: BiometricAuthResult = BiometricAuthResult(
        authenticated = true,
        error = null,
    ),
    var defaultShareResult: ShareContentResult = ShareContentResult(
        completed = true,
        error = null,
    ),
    var defaultBarcodeResult: BarcodeScanResult = BarcodeScanResult(
        value = "vmux://pair/mock",
        format = BarcodeFormat.QR,
        cancelled = false,
        error = null,
    ),
    var defaultPushToken: String? = "mock-fcm-token",
    var defaultPermissionStatus: PermissionStatus = PermissionStatus.GRANTED,
) : VmuxDeviceBackend {
    data class RecordedBiometricRequest(
        val requestId: Long,
        val reason: String,
        val allowDeviceCredential: Boolean,
    )

    data class RecordedShareRequest(
        val requestId: Long,
        val title: String?,
        val text: String?,
        val url: String?,
    )

    data class RecordedBarcodeRequest(
        val requestId: Long,
        val formats: List<BarcodeFormat>,
    )

    data class RecordedPermissionRequest(
        val requestId: Long,
        val kind: PermissionKind,
    )

    data class RecordedSystemBarsUpdate(
        val style: SystemBarsStyle,
        val translucent: Boolean,
    )

    val triggeredHaptics: MutableList<HapticStyle> = mutableListOf()
    val biometricRequests: MutableList<RecordedBiometricRequest> = mutableListOf()
    val shareRequests: MutableList<RecordedShareRequest> = mutableListOf()
    val barcodeRequests: MutableList<RecordedBarcodeRequest> = mutableListOf()
    var pushRegistrationCount: Int = 0
        private set
    val permissionRequests: MutableList<RecordedPermissionRequest> = mutableListOf()
    val openAppSettingsRequestIds: MutableList<Long> = mutableListOf()
    val systemBarsUpdates: MutableList<RecordedSystemBarsUpdate> = mutableListOf()
    val orientationLocks: MutableList<ScreenOrientation> = mutableListOf()
    val keepAwakeStates: MutableList<Boolean> = mutableListOf()

    val biometricResultQueue: ArrayDeque<BiometricAuthResult> = ArrayDeque()
    val shareResultQueue: ArrayDeque<ShareContentResult> = ArrayDeque()
    val barcodeResultQueue: ArrayDeque<BarcodeScanResult> = ArrayDeque()
    val pushTokenQueue: ArrayDeque<String?> = ArrayDeque()
    val permissionStatusQueue: ArrayDeque<PermissionStatus> = ArrayDeque()

    override fun triggerHaptic(style: HapticStyle) {
        triggeredHaptics.add(style)
    }

    override fun requestBiometricAuth(
        requestId: Long,
        reason: String,
        allowDeviceCredential: Boolean,
        completion: (BiometricAuthResult) -> Unit,
    ) {
        biometricRequests.add(
            RecordedBiometricRequest(
                requestId = requestId,
                reason = reason,
                allowDeviceCredential = allowDeviceCredential,
            ),
        )
        val result = biometricResultQueue.removeFirstOrNull() ?: defaultBiometricResult
        completion(result)
    }

    override fun shareContent(
        requestId: Long,
        title: String?,
        text: String?,
        url: String?,
        completion: (ShareContentResult) -> Unit,
    ) {
        shareRequests.add(
            RecordedShareRequest(
                requestId = requestId,
                title = title,
                text = text,
                url = url,
            ),
        )
        val result = shareResultQueue.removeFirstOrNull() ?: defaultShareResult
        completion(result)
    }

    override fun scanBarcode(
        requestId: Long,
        formats: List<BarcodeFormat>,
        completion: (BarcodeScanResult) -> Unit,
    ) {
        barcodeRequests.add(RecordedBarcodeRequest(requestId = requestId, formats = formats))
        val result = barcodeResultQueue.removeFirstOrNull() ?: defaultBarcodeResult
        completion(result)
    }

    override fun registerPush(completion: (String?) -> Unit) {
        pushRegistrationCount += 1
        val token = if (pushTokenQueue.isNotEmpty()) {
            pushTokenQueue.removeFirst()
        } else {
            defaultPushToken
        }
        completion(token)
    }

    override fun requestPermission(
        requestId: Long,
        kind: PermissionKind,
        completion: (PermissionStatus) -> Unit,
    ) {
        permissionRequests.add(RecordedPermissionRequest(requestId = requestId, kind = kind))
        val status = permissionStatusQueue.removeFirstOrNull() ?: defaultPermissionStatus
        completion(status)
    }

    override fun openAppSettings(requestId: Long) {
        openAppSettingsRequestIds.add(requestId)
    }

    override fun updateSystemBars(style: SystemBarsStyle, translucent: Boolean) {
        systemBarsUpdates.add(RecordedSystemBarsUpdate(style = style, translucent = translucent))
    }

    override fun lockOrientation(orientation: ScreenOrientation) {
        orientationLocks.add(orientation)
    }

    override fun setKeepAwake(enabled: Boolean) {
        keepAwakeStates.add(enabled)
    }

    fun reset() {
        triggeredHaptics.clear()
        biometricRequests.clear()
        shareRequests.clear()
        barcodeRequests.clear()
        pushRegistrationCount = 0
        permissionRequests.clear()
        openAppSettingsRequestIds.clear()
        systemBarsUpdates.clear()
        orientationLocks.clear()
        keepAwakeStates.clear()
        biometricResultQueue.clear()
        shareResultQueue.clear()
        barcodeResultQueue.clear()
        pushTokenQueue.clear()
        permissionStatusQueue.clear()
    }
}
