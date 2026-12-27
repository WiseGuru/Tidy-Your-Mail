package app.mailtidy.android

import android.content.Context
import android.net.ConnectivityManager
import android.net.Network
import android.net.NetworkCapabilities
import app.mailtidy.android.engine.Engine
import app.mailtidy.android.engine.Failure
import app.mailtidy.android.engine.InternalException
import app.mailtidy.android.engine.Watcher
import java.io.File
import java.util.concurrent.ConcurrentHashMap
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharedFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/** What an account is doing. `of` is 0 where nobody knows how much there is. */
data class Progress(val what: String, val done: Int, val of: Int)

val Failure.reason: String
    get() = when (this) {
        is Failure.SignIn -> text
        is Failure.Offline -> text
        is Failure.Gone -> text
        is Failure.Refused -> text
    }

/**
 * The way to the Rust side, which does everything with mail. It lives as long as the app, so that a
 * check or a change goes on while the person looks at another screen.
 */
class Mail(private val app: Context) {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private val connections = app.getSystemService(ConnectivityManager::class.java)
    private val checking = ConcurrentHashMap.newKeySet<String>()

    private val versions = MutableStateFlow(0)
    private val progressing = MutableStateFlow<Map<String, Progress>>(emptyMap())
    private val problems = MutableSharedFlow<String>(extraBufferCapacity = 4)

    /** Goes up when something that a screen shows may be different. */
    val version: StateFlow<Int> = versions
    val progress: StateFlow<Map<String, Progress>> = progressing

    /** Said once, and only for what the person asked for just now. The rest is in Alerts. */
    val problem: SharedFlow<String> = problems

    @Volatile
    private var withoutLimit = false

    private val watcher = object : Watcher {
        override fun changed() = versions.update { it + 1 }

        override fun progress(account: String, what: String, done: UInt, of: UInt) =
            progressing.update { it + (account to Progress(what, done.toInt(), of.toInt())) }
    }

    private val engine by lazy { Engine(File(app.noBackupFilesDir, "mail").path, KeystoreSignIns(app), watcher) }

    /** Everything that goes wrong comes back as a `Failure`, with words for the person. */
    suspend fun <T> ask(task: Engine.() -> T): T = withContext(Dispatchers.IO) {
        try {
            engine.task()
        } catch (_: InternalException) {
            // Its own text could quote mail.
            throw Failure.Refused("Something went wrong in the app. Try again.")
        }
    }

    private suspend fun tell(aloud: Boolean, work: suspend () -> Unit) {
        try {
            work()
        } catch (why: Failure) {
            // The Rust side has noted it for Alerts, and what waits stays in its queue.
            if (aloud) problems.emit(why.reason)
        }
    }

    fun check(account: String, aloud: Boolean) {
        if (!checking.add(account)) return
        progressing.update { it + (account to Progress("Checking your mail", 0, 0)) }
        scope.launch {
            try {
                tell(aloud) { ask { sync(account) } }
            } finally {
                checking.remove(account)
                progressing.update { it - account }
            }
            readWithAi()
        }
    }

    /** Has the AI model read the new mail, if the person chose one. */
    fun readWithAi() {
        scope.launch {
            try {
                tell(aloud = false) { ask { readWithAi() } }
            } finally {
                progressing.update { it - AI }
            }
        }
    }

    fun stopAi() {
        scope.launch { tell(aloud = true) { ask { stopAi() } } }
    }

    fun checkAll(aloud: Boolean) {
        scope.launch { tell(aloud) { ask { accounts() }.forEach { check(it.id, aloud) } } }
    }

    /** Checks the accounts that weren't checked in the last minutes. */
    private fun checkOld() {
        scope.launch {
            tell(aloud = false) {
                val old = System.currentTimeMillis() / 1000 - FRESH_SECONDS
                ask { accounts() }
                    .filter { !it.needsSignIn && (it.checkedAt ?: 0) < old }
                    .forEach { check(it.id, aloud = false) }
            }
            work()
        }
    }

    /** Has the mail services make the changes that wait. */
    fun work() {
        scope.launch { tell(aloud = false) { ask { work() } } }
    }

    fun shareContacts(on: Boolean) {
        scope.launch {
            tell(aloud = true) {
                val addresses = if (on) contactAddresses(app) else emptyList()
                ask { setPhoneContacts(addresses) }
            }
        }
    }

    /** The lists of scam sites are large, so they aren't downloaded over mobile data. */
    private fun updateLists() {
        if (!withoutLimit) return
        scope.launch { tell(aloud = false) { ask { if (accounts().isNotEmpty()) updateLists() } } }
    }

    private val network = object : ConnectivityManager.NetworkCallback() {
        override fun onAvailable(network: Network) = checkOld()

        override fun onCapabilitiesChanged(network: Network, can: NetworkCapabilities) {
            val before = withoutLimit
            withoutLimit = can.hasCapability(NetworkCapabilities.NET_CAPABILITY_NOT_METERED)
            if (withoutLimit && !before) updateLists()
        }

        override fun onLost(network: Network) {
            withoutLimit = false
        }
    }

    /** While the app can be seen. New mail at any other time is stage 3 of docs/android-plan.md. */
    fun start() {
        withoutLimit = false
        connections.registerDefaultNetworkCallback(network)
    }

    fun stop() = connections.unregisterNetworkCallback(network)

    fun connected(account: String) {
        check(account, aloud = true)
        updateLists()
    }

    companion object {
        /** Whose progress it is, where others have an account. As in `engine/ai.rs`. */
        const val AI = "ai"
        private const val FRESH_SECONDS = 5 * 60
    }
}
