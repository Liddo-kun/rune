package dev.rune

import android.app.Activity
import android.app.Application
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.util.Log

/**
 * Android backend of `KeepAwakeGuard::system` (`crates/rune/src/platform/android/keep_awake.rs`).
 *
 * UPSTREAM-DIVERGENCE: Tandem's fork. Upstream Rune has no Android keep-awake; Tandem needs the
 * process kept alive while the app has work in flight, or Android freezes or kills it about a
 * minute after it leaves the screen.
 *
 * On Android "keep the system working" means a foreground service. The app names its own service
 * class in `<application>` meta-data [META_SERVICE]; it must call `startForeground` when started.
 * Without that meta-data [setHeld] answers false and Rust reports keep-awake as unsupported.
 *
 * The service runs only while a hold is taken AND no activity of the app is resumed: in front the
 * app needs no help, and it would only add a notification. It is started when the last activity
 * pauses (Android 12+ lets an app start a foreground service while it is still visible or in its
 * short grace after leaving), or when a hold is taken while already in the background (which
 * Android may refuse; that is logged). After the last hold is released it lingers [LINGER_MS]
 * before stopping, so a hold dropped and retaken between two runs does not need a new start from
 * the background.
 */
internal object RuneKeepAwake : Application.ActivityLifecycleCallbacks {
    /** `<application>` meta-data: the fully qualified class name of the app's foreground service. */
    const val META_SERVICE: String = "dev.rune.keep_awake_service"

    private const val TAG: String = "RuneKeepAwake"
    private const val LINGER_MS: Long = 10_000

    private val main = Handler(Looper.getMainLooper())
    private val stopLater = Runnable { update(lingered = true) }

    // Main thread only.
    private var app: Application? = null
    private var service: Class<*>? = null
    private var resumed = 0
    private var running = false

    @Volatile
    private var held = false

    /** From `RuneActivity.onCreate`: remembers the application and follows its activities. */
    fun attach(activity: Activity) {
        if (app != null) return
        val application = activity.application
        app = application
        service = serviceClass(application)
        application.registerActivityLifecycleCallbacks(this)
    }

    /**
     * From Rust (any thread): the first hold taken (`true`) or the last released (`false`).
     * Returns whether the app declares a keep-alive service.
     */
    @JvmStatic
    fun setHeld(value: Boolean): Boolean {
        held = value
        main.post { update(lingered = false) }
        return app == null || service != null
    }

    private fun update(lingered: Boolean) {
        val application = app ?: return
        val cls = service ?: return
        val want = held && resumed == 0
        if (want) {
            main.removeCallbacks(stopLater)
            if (running) return
            try {
                application.startForegroundService(Intent(application, cls))
                running = true
            } catch (e: Exception) {
                // ForegroundServiceStartNotAllowedException (Android 12+) when started from the background.
                Log.w(TAG, "keep-alive service not started: $e")
            }
            return
        }
        if (!running) return
        if (!held && resumed == 0 && !lingered) {
            main.removeCallbacks(stopLater)
            main.postDelayed(stopLater, LINGER_MS)
            return
        }
        main.removeCallbacks(stopLater)
        application.stopService(Intent(application, cls))
        running = false
    }

    private fun serviceClass(application: Application): Class<*>? {
        return try {
            @Suppress("DEPRECATION")
            val info = application.packageManager.getApplicationInfo(application.packageName, PackageManager.GET_META_DATA)
            val name = info.metaData?.getString(META_SERVICE) ?: return null
            Class.forName(name)
        } catch (e: Exception) {
            Log.w(TAG, "no keep-alive service: $e")
            null
        }
    }

    override fun onActivityResumed(activity: Activity) {
        resumed += 1
        update(lingered = false)
    }

    override fun onActivityPaused(activity: Activity) {
        resumed = maxOf(0, resumed - 1)
        update(lingered = false)
    }

    override fun onActivityCreated(activity: Activity, savedInstanceState: Bundle?) {}
    override fun onActivityStarted(activity: Activity) {}
    override fun onActivityStopped(activity: Activity) {}
    override fun onActivitySaveInstanceState(activity: Activity, outState: Bundle) {}
    override fun onActivityDestroyed(activity: Activity) {}
}
