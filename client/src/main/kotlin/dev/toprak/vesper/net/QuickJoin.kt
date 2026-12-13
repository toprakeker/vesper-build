package dev.toprak.vesper.net

import dev.toprak.vesper.Vesper
import net.fabricmc.fabric.api.client.networking.v1.ClientPlayConnectionEvents
import net.fabricmc.fabric.api.client.event.lifecycle.v1.ClientTickEvents
import net.minecraft.client.Minecraft
import net.minecraft.client.gui.screens.ConnectScreen
import net.minecraft.client.gui.screens.Screen
import net.minecraft.client.multiplayer.ServerData
import net.minecraft.client.multiplayer.resolver.ServerAddress

/**
 * Joins a network card: connects to its address with the vanilla ConnectScreen; if the card names a Velocity
 * backend, sends `/server <backend>` once the lobby has settled (Velocity handles the command itself).
 */
object QuickJoin {
    private const val SWITCH_DELAY_TICKS = 30

    private var pendingBackend: String? = null
    private var countdown = -1

    fun init() {
        ClientPlayConnectionEvents.JOIN.register { _, _, _ -> if (pendingBackend != null) countdown = SWITCH_DELAY_TICKS }
        ClientPlayConnectionEvents.DISCONNECT.register { _, _ -> pendingBackend = null; countdown = -1 }
        ClientTickEvents.END_CLIENT_TICK.register { mc ->
            if (countdown < 0) return@register
            if (--countdown > 0) return@register
            countdown = -1
            val backend = pendingBackend ?: return@register
            pendingBackend = null
            val conn = mc.connection ?: return@register
            Vesper.log.info("Quick join: switching to backend '{}'", backend)
            conn.sendCommand("server $backend")
        }
    }

    fun join(parent: Screen, card: NetworkCard) {
        val mc = Minecraft.getInstance()
        pendingBackend = card.backend
        countdown = -1
        val data = ServerData(card.title, card.address, ServerData.Type.OTHER)
        Vesper.log.info("Quick join: {} via {}", card.id, card.address)
        ConnectScreen.startConnecting(parent, mc, ServerAddress.parseString(card.address), data, false, null)
    }
}
