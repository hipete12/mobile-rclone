package com.mobilerclone

import android.content.Context
import android.net.ConnectivityManager
import android.net.Network
import android.net.NetworkCapabilities
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow

/** What the user wants for work in the background. */
data class JobSettings(
    /** Nothing runs until the user turns this off. */
    val suspended: Boolean = false,
    /** Nothing that needs the network runs while the phone uses mobile data. */
    val waitForWifi: Boolean = true
)

/** Why background jobs wait. */
enum class JobHold {
    SUSPENDED,

    /** Only what needs the network waits. */
    MOBILE_DATA
}

/**
 * Says whether background jobs may run: transfers, copies and the making of small copies. All of
 * them follow [hold], and go on by themselves when it ends.
 */
class BackgroundJobs(initial: JobSettings = JobSettings(), onMobileData: Boolean = false, private val save: (JobSettings) -> Unit = {}) {
    private val lock = Any()
    private var mobileData = onMobileData
    private val _settings = MutableStateFlow(initial)
    val settings: StateFlow<JobSettings> = _settings.asStateFlow()

    private val _hold = MutableStateFlow(holdNow())

    /** Null while jobs may run. */
    val hold: StateFlow<JobHold?> = _hold.asStateFlow()

    private fun holdNow(): JobHold? = when {
        _settings.value.suspended -> JobHold.SUSPENDED
        _settings.value.waitForWifi && mobileData -> JobHold.MOBILE_DATA
        else -> null
    }

    fun change(edit: (JobSettings) -> JobSettings) = synchronized(lock) {
        val next = edit(_settings.value)
        if (next == _settings.value) return
        _settings.value = next
        _hold.value = holdNow()
        save(next)
    }

    fun setMobileData(on: Boolean) = synchronized(lock) {
        mobileData = on
        _hold.value = holdNow()
    }

    /** Follows the connection of the phone for as long as the app lives. */
    fun watchConnection(context: Context) {
        val connectivity = context.getSystemService(ConnectivityManager::class.java) ?: return
        runCatching {
            setMobileData(connectivity.getNetworkCapabilities(connectivity.activeNetwork).isMobileData())
            connectivity.registerDefaultNetworkCallback(object : ConnectivityManager.NetworkCallback() {
                override fun onCapabilitiesChanged(network: Network, networkCapabilities: NetworkCapabilities) =
                    setMobileData(networkCapabilities.isMobileData())
                // Without any connection the last answer stays, so that nothing starts in between.
            })
        }
    }
}

/** A VPN also names the connection that it uses. */
internal fun NetworkCapabilities?.isMobileData(): Boolean = this != null &&
    hasTransport(NetworkCapabilities.TRANSPORT_CELLULAR) &&
    !hasTransport(NetworkCapabilities.TRANSPORT_WIFI) &&
    !hasTransport(NetworkCapabilities.TRANSPORT_ETHERNET)
