package dev.toprak.vesper.net

import androidx.compose.runtime.mutableStateMapOf
import dev.toprak.vesper.Vesper
import net.minecraft.client.Minecraft
import net.minecraft.client.multiplayer.ServerData
import net.minecraft.client.multiplayer.ServerStatusPinger
import net.minecraft.server.network.EventLoopGroupHolder
import java.util.concurrent.Executors
import java.util.concurrent.ThreadFactory

/**
 * One destination on Toprak's Velocity network. `backend` = Velocity server name to switch to after joining.
 * `item` = vanilla item id drawn as the card's icon (the game's own texture); `hue` = the card's identity colour
 * (ARGB), used only as a faint wash behind the icon.
 */
data class NetworkCard(
    val id: String,
    val title: String,
    val blurb: String,
    val address: String,
    val backend: String? = null,
    val item: String = "compass",
    val fallbackItem: String = "compass",
    val hue: Long = 0xFF1F4DFF,
)

object NetworkCards {
    const val NETWORK = "lobby.minecraft.toprakeker.com"

    // All backends sit behind one Velocity proxy without forced hosts, so they share the proxy's address.
    // A card with its own hostname later (forced host / per-map route) gets its own ping automatically.
    val all = listOf(
        NetworkCard("lobby", "Lobby", "Hub and map menu", NETWORK, item = "compass", hue = 0xFF3D65FF),
        NetworkCard("law", "LAW", "Unstable Law Fight", NETWORK, "law", item = "mace", fallbackItem = "iron_sword", hue = 0xFFF5B544),
        NetworkCard("practice", "Spear Practice", "Elytra spear drills", NETWORK, "practice", item = "iron_spear", fallbackItem = "trident", hue = 0xFF2CC3D6),
        NetworkCard("agyl", "AGYL", "Nether boss fight", NETWORK, "agyl", item = "nether_star", hue = 0xFFF0525C),
        NetworkCard("mafia", "Mafia", "The Mafia Simulator", NETWORK, "mafia", item = "name_tag", hue = 0xFFA77BFF),
    )
}

sealed interface PingState {
    data object Checking : PingState
    data class Online(val online: Int, val max: Int, val latencyMs: Long?) : PingState
    data class Offline(val reason: String) : PingState
}

/**
 * Vanilla status ping (the same ServerStatusPinger the multiplayer list uses), one request per unique address,
 * repeated every [INTERVAL_MS] while a menu that shows cards is open. Connect/resolve happens on a small daemon
 * thread (it blocks); results are applied on the client thread into Compose state.
 */
object NetworkStatus {
    const val INTERVAL_MS = 15_000L
    private const val TIMEOUT_MS = 7_000L

    val states = mutableStateMapOf<String, PingState>()

    private val pinger = ServerStatusPinger()
    private val io = Executors.newSingleThreadExecutor(ThreadFactory { r ->
        Thread(r, "Vesper status ping").apply { isDaemon = true }
    })
    private val lastStart = HashMap<String, Long>()
    private val inFlight = HashMap<String, Pair<ServerData, Long>>()
    private var active = false

    fun start() { active = true }

    /** Ask again right away (the play card's "Check again" when the network didn't answer). */
    fun retryNow() {
        lastStart.clear()
        for (a in NetworkCards.all.map { it.address }.distinct()) if (states[a] is PingState.Offline) states[a] = PingState.Checking
    }

    fun stop() {
        if (!active) return
        active = false
        inFlight.clear()
        runCatching { pinger.removeAll() }
    }

    /** Called every client tick (client thread). */
    fun tick(enabled: Boolean) {
        if (!active) return
        runCatching { pinger.tick() }
        val now = System.currentTimeMillis()
        // time out pings that never answered
        inFlight.entries.removeIf { (address, pair) ->
            val (data, started) = pair
            if (now - started > TIMEOUT_MS) {
                val p = data.players
                states[address] = when {
                    p != null -> PingState.Online(p.online(), p.max(), null) // status arrived, pong didn't
                    states[address] is PingState.Online -> states[address]!! // keep the last good result
                    else -> PingState.Offline(reasonOf(data))
                }
                true
            } else false
        }
        if (!enabled) return
        for (address in NetworkCards.all.map { it.address }.distinct()) {
            if (address in inFlight) continue
            val last = lastStart[address]
            if (last != null && now - last < INTERVAL_MS) continue
            launch(address, now)
        }
    }

    private fun launch(address: String, now: Long) {
        lastStart[address] = now
        if (states[address] == null) states[address] = PingState.Checking
        val data = ServerData(address, address, ServerData.Type.OTHER)
        inFlight[address] = data to now
        val mc = Minecraft.getInstance()
        val group = EventLoopGroupHolder.remote(mc.options.useNativeTransport())
        io.execute {
            try {
                pinger.pingServer(
                    data,
                    {},
                    {
                        // pong received: players + ping are both filled in now
                        mc.schedule {
                            val p = data.players
                            states[address] = PingState.Online(p?.online() ?: 0, p?.max() ?: 0, data.ping.takeIf { it >= 0 })
                            inFlight.remove(address)
                        }
                    },
                    group,
                )
            } catch (t: Throwable) {
                mc.schedule {
                    states[address] = PingState.Offline(if (t is java.net.UnknownHostException) "Unknown host" else "Can't reach")
                    inFlight.remove(address)
                }
                Vesper.log.debug("status ping {} failed: {}", address, t.toString())
            }
        }
    }

    private fun reasonOf(data: ServerData): String {
        val motd = data.motd?.string.orEmpty()
        return if (motd.contains("resolve", ignoreCase = true) || motd.contains("unknown", ignoreCase = true)) "Unknown host" else "Can't reach"
    }
}
