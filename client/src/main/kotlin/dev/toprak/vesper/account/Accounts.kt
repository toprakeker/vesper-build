package dev.toprak.vesper.account

import dev.toprak.vesper.Vesper
import net.minecraft.client.Minecraft
import java.util.concurrent.Executors

/**
 * The account list: the session the game was launched with (from the Vesper launcher, which itself reads the
 * Modrinth App's active account), then every account in the Modrinth App's app.db. Loaded off the client thread;
 * results land in [state].
 */
object Accounts {
    sealed interface State
    data object Loading : State
    data class Loaded(val accounts: List<Account>, val dbFound: Boolean, val error: String?) : State

    @Volatile var state: State = Loading
        private set
    @Volatile var revision = 0
        private set

    private val io = Executors.newSingleThreadExecutor { r -> Thread(r, "Vesper-Accounts").apply { isDaemon = true } }

    fun refresh(onDone: (() -> Unit)? = null) {
        io.execute {
            val mc = Minecraft.getInstance()
            val launch = SessionSwitcher.launchUser
            val out = ArrayList<Account>()
            if (launch != null) out += Account(launch.profileId, launch.name, Account.Source.LAUNCH, null,
                ModrinthApp.jwtClaim(launch.accessToken, "exp") ?: 0L)
            var error: String? = null
            val db = runCatching { ModrinthApp.find() }.getOrNull()
            if (db != null) {
                runCatching { ModrinthApp.read(db) }
                    .onSuccess { list -> out.addAll(list) }
                    .onFailure { error = "Couldn't read the Modrinth App's accounts (${it.javaClass.simpleName})"; Vesper.log.warn("Accounts: {}", error) }
            }
            // the launch account and its Modrinth row are the same person: keep one card (the switchable Modrinth one
            // carries the fresher token, the launch one the session in use)
            val merged = out.groupBy { it.uuid }.values.map { same ->
                same.firstOrNull { it.source == Account.Source.MODRINTH && !it.expired } ?: same.first()
            }
            state = Loaded(merged, db != null, error)
            revision++
            mc.execute { onDone?.invoke() }
        }
    }
}
