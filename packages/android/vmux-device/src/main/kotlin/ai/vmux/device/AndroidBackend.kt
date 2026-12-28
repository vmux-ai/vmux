package ai.vmux.device

import android.content.Context
import android.content.Intent
import android.os.Build
import android.os.VibrationEffect
import android.os.Vibrator
import android.os.VibratorManager
import androidx.biometric.BiometricManager
import androidx.biometric.BiometricPrompt
import androidx.core.content.ContextCompat
import androidx.fragment.app.FragmentActivity

class AndroidVmuxDeviceBackend(
    private val context: Context,
    private val activityProvider: () -> FragmentActivity?,
    private val barcodeScanner: ((List<BarcodeFormat>, (BarcodeScanResult) -> Unit) -> Unit)? = null,
    private val pushRegistrar: (((String?) -> Unit) -> Unit)? = null,
) : VmuxDeviceBackend {
    override fun triggerHaptic(style: HapticStyle) {
        val vibrator = resolveVibrator() ?: return
        if (!vibrator.hasVibrator()) {
            return
        }
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            val effect = when (style) {
                HapticStyle.LIGHT, HapticStyle.SELECTION ->
                    VibrationEffect.createPredefined(VibrationEffect.EFFECT_TICK)
                HapticStyle.MEDIUM, HapticStyle.SUCCESS ->
                    VibrationEffect.createPredefined(VibrationEffect.EFFECT_CLICK)
                HapticStyle.HEAVY ->
                    VibrationEffect.createPredefined(VibrationEffect.EFFECT_HEAVY_CLICK)
                HapticStyle.WARNING, HapticStyle.ERROR ->
                    VibrationEffect.createPredefined(VibrationEffect.EFFECT_DOUBLE_CLICK)
            }
            vibrator.vibrate(effect)
        } else if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            val durationMs = when (style) {
                HapticStyle.LIGHT, HapticStyle.SELECTION -> 10L
                HapticStyle.MEDIUM, HapticStyle.SUCCESS -> 20L
                HapticStyle.HEAVY -> 35L
                HapticStyle.WARNING -> 45L
                HapticStyle.ERROR -> 60L
            }
            vibrator.vibrate(
                VibrationEffect.createOneShot(durationMs, VibrationEffect.DEFAULT_AMPLITUDE),
            )
        } else {
            @Suppress("DEPRECATION")
            vibrator.vibrate(20L)
        }
    }

    override fun requestBiometricAuth(
        requestId: Long,
        reason: String,
        allowDeviceCredential: Boolean,
        completion: (BiometricAuthResult) -> Unit,
    ) {
        val activity = activityProvider()
        if (activity == null) {
            completion(
                BiometricAuthResult(
                    authenticated = false,
                    error = "no host FragmentActivity available for BiometricPrompt",
                ),
            )
            return
        }

        val authenticators = if (allowDeviceCredential) {
            BiometricManager.Authenticators.BIOMETRIC_STRONG or
                BiometricManager.Authenticators.DEVICE_CREDENTIAL
        } else {
            BiometricManager.Authenticators.BIOMETRIC_STRONG
        }

        val executor = ContextCompat.getMainExecutor(activity)
        activity.runOnUiThread {
            val prompt = BiometricPrompt(
                activity,
                executor,
                object : BiometricPrompt.AuthenticationCallback() {
                    override fun onAuthenticationSucceeded(
                        result: BiometricPrompt.AuthenticationResult,
                    ) {
                        completion(BiometricAuthResult(authenticated = true, error = null))
                    }

                    override fun onAuthenticationError(
                        errorCode: Int,
                        errString: CharSequence,
                    ) {
                        completion(
                            BiometricAuthResult(
                                authenticated = false,
                                error = errString.toString(),
                            ),
                        )
                    }
                },
            )
            val builder = BiometricPrompt.PromptInfo.Builder()
                .setTitle(reason)
                .setAllowedAuthenticators(authenticators)
            if (!allowDeviceCredential) {
                builder.setNegativeButtonText(
                    activity.getString(android.R.string.cancel),
                )
            }
            prompt.authenticate(builder.build())
        }
    }

    override fun shareContent(
        requestId: Long,
        title: String?,
        text: String?,
        url: String?,
        completion: (ShareContentResult) -> Unit,
    ) {
        val body = listOfNotNull(
            text?.takeIf { it.isNotBlank() },
            url?.takeIf { it.isNotBlank() },
        ).joinToString("\n")
        val subject = title?.takeIf { it.isNotBlank() }

        if (body.isEmpty() && subject == null) {
            completion(
                ShareContentResult(
                    completed = false,
                    error = "share request requires at least one of title, text, or url",
                ),
            )
            return
        }

        val sendIntent = Intent(Intent.ACTION_SEND).apply {
            type = "text/plain"
            if (subject != null) {
                putExtra(Intent.EXTRA_SUBJECT, subject)
            }
            putExtra(Intent.EXTRA_TEXT, body.ifEmpty { subject })
        }
        val chooser = Intent.createChooser(sendIntent, subject)
        val activity = activityProvider()
        try {
            if (activity != null) {
                activity.runOnUiThread {
                    activity.startActivity(chooser)
                    completion(ShareContentResult(completed = true, error = null))
                }
            } else {
                chooser.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
                context.startActivity(chooser)
                completion(ShareContentResult(completed = true, error = null))
            }
        } catch (error: Throwable) {
            completion(ShareContentResult(completed = false, error = error.message))
        }
    }

    override fun scanBarcode(
        requestId: Long,
        formats: List<BarcodeFormat>,
        completion: (BarcodeScanResult) -> Unit,
    ) {
        val scanner = barcodeScanner
        if (scanner == null) {
            completion(
                BarcodeScanResult(
                    value = null,
                    format = null,
                    cancelled = false,
                    error = "no barcode scanner configured on AndroidVmuxDeviceBackend",
                ),
            )
            return
        }
        scanner(formats, completion)
    }

    override fun registerPush(completion: (String?) -> Unit) {
        val registrar = pushRegistrar
        if (registrar == null) {
            completion(null)
            return
        }
        registrar(completion)
    }

    private fun resolveVibrator(): Vibrator? {
        return if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
            val manager = context.getSystemService(Context.VIBRATOR_MANAGER_SERVICE)
                as? VibratorManager
            manager?.defaultVibrator
        } else {
            @Suppress("DEPRECATION")
            context.getSystemService(Context.VIBRATOR_SERVICE) as? Vibrator
        }
    }

    companion object {
        fun inspectBiometricAvailability(context: Context): BiometricAvailability {
            val manager = BiometricManager.from(context)
            val biometricReady = manager.canAuthenticate(
                BiometricManager.Authenticators.BIOMETRIC_STRONG,
            ) == BiometricManager.BIOMETRIC_SUCCESS
            val deviceCredentialReady = manager.canAuthenticate(
                BiometricManager.Authenticators.DEVICE_CREDENTIAL,
            ) == BiometricManager.BIOMETRIC_SUCCESS

            val kind = when {
                biometricReady -> BiometricKind.FINGERPRINT
                deviceCredentialReady -> BiometricKind.DEVICE_CREDENTIAL
                else -> BiometricKind.NONE
            }
            return BiometricAvailability(
                kind = kind,
                enrolled = biometricReady,
                deviceCredentialAvailable = deviceCredentialReady,
            )
        }

        fun safeAreaInsetsFromPx(
            topPx: Int,
            rightPx: Int,
            bottomPx: Int,
            leftPx: Int,
            density: Float,
        ): SafeAreaInsets {
            val scale = if (density > 0f) density else 1f
            return SafeAreaInsets(
                top = topPx / scale,
                right = rightPx / scale,
                bottom = bottomPx / scale,
                left = leftPx / scale,
            )
        }
    }
}
