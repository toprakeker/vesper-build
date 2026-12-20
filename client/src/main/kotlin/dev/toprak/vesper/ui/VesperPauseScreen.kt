package dev.toprak.vesper.ui

import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import dev.toprak.vesper.Vesper
import dev.toprak.vesper.VesperConfig
import dev.toprak.vesper.media.SystemMedia
import net.fabricmc.loader.api.FabricLoader
import net.minecraft.client.gui.GuiGraphics
import net.minecraft.client.gui.screens.Screen
import net.minecraft.client.gui.screens.ShareToLanScreen
import net.minecraft.client.gui.screens.achievement.StatsScreen
import net.minecraft.client.gui.screens.advancements.AdvancementsScreen
import net.minecraft.client.gui.screens.options.OptionsScreen
import net.minecraft.client.multiplayer.ClientLevel
import net.minecraft.network.chat.CommonComponents
import org.polyfrost.compose.minecraft.screen.ComposeScreen

interface PauseActions {
    fun resume()
    fun options()
    fun advancements()
    fun statistics()
    val hasMods: Boolean
    fun mods()
    /** Singleplayer and not shared yet. */
    val canOpenToLan: Boolean
    fun openToLan()
    /** "Save and Quit to Title" in singleplayer, "Disconnect" on a server (the game's own label). */
    val quitLabel: String
    fun quit()
    fun classic()
    fun modSettings()
    fun accounts()
}

/**
 * The Vesper pause menu (the game's Game Menu). Opened in place of the vanilla PauseScreen by [Vesper]'s
 * ScreenEvents hook (no mixin). Pauses a singleplayer game like the vanilla screen. Every button opens the same
 * vanilla screen the vanilla menu would, with this screen as the parent, so "Done" comes back here.
 */
class VesperPauseScreen : ComposeScreen(RenderMode.ON_DEMAND, VesperOptions) {

    /** 0..1 open progress, driven by the composable's spring; the world blur follows it (materialize, not fade). */
    internal var appear by mutableFloatStateOf(0f)
    /** Set when something asks to close (Esc, Resume): the composable plays the exit spring, then calls [finishClose]. */
    internal var closing by mutableStateOf(false)
    /** The player (or our own button) closed it, so a quick close is not a failure. */
    private var userClosed = false
    private var quitting = false

    val actions = object : PauseActions {
        override fun resume() = requestClose()
        override fun options() = go { OptionsScreen(this@VesperPauseScreen, client.options) }
        override fun advancements() = go {
            val conn = client.player?.connection ?: error("no connection")
            AdvancementsScreen(conn.advancements, this@VesperPauseScreen)
        }
        override fun statistics() = go { StatsScreen(this@VesperPauseScreen, client.player!!.stats) }
        // the pause menu has its own "Mod settings" tile (VesperConfig): "Mods" is only Mod Menu's list
        override val hasMods: Boolean = FabricLoader.getInstance().isModLoaded("modmenu")
        override fun mods() = go { dev.toprak.vesper.ui.modsScreen(this@VesperPauseScreen) }
        override fun modSettings() = go { dev.toprak.vesper.vconfig.VcScreen(parent = this@VesperPauseScreen) }
        // through go(): a quick visit no longer counts toward the breaker (0.5.3 opened it directly)
        override fun accounts() = go { dev.toprak.vesper.account.AccountsScreen(this@VesperPauseScreen) }
        override val canOpenToLan: Boolean
            get() = client.hasSingleplayerServer() && client.singleplayerServer?.isPublished == false
        override fun openToLan() = go { ShareToLanScreen(this@VesperPauseScreen) }
        override val quitLabel: String get() = CommonComponents.disconnectButtonLabel(client.isLocalServer).string
        override fun quit() {
            // one way out per menu: a double click queued two disconnects (vanilla greys its button after the first)
            if (quitting) return
            quitting = true
            userClosed = true
            client.schedule {
                // same as the vanilla button: a pending chat report gets its own prompt first
                runCatching {
                    client.reportingContext.draftReportHandled(client, this@VesperPauseScreen, {
                        client.disconnectFromWorld(ClientLevel.DEFAULT_QUIT_MESSAGE)
                    }, true)
                }.onFailure {
                    Vesper.log.warn("Couldn't leave the world through the report check; disconnecting directly", it)
                    client.disconnectFromWorld(ClientLevel.DEFAULT_QUIT_MESSAGE)
                }
            }
        }
        override fun classic() { userClosed = true; client.schedule { Vesper.openClassicPause(client) } }
    }

    /** Navigation happens after the current Compose frame, never inside it. */
    private inline fun go(crossinline make: () -> Screen) {
        userClosed = true
        client.schedule {
            runCatching { make() }.onSuccess { client.setScreen(it) }
                .onFailure { Vesper.log.warn("Couldn't open screen", it) }
        }
    }

    @Composable
    override fun compose() {
        VesperPause(this, actions, client)
    }

    override fun init() {
        super.init()
        closing = false
        if (VesperConfig.musicWidget) SystemMedia.start()
        Vesper.pauseOpened()
    }

    override fun removed() {
        super.removed()
        SystemMedia.stop()
        Vesper.pauseRemoved(userClosed)
        userClosed = false
    }

    /** Another screen is opened on top on purpose (VesperConfig by its key): not a failed open. */
    fun navigatingAway() { userClosed = true }

    /** Pauses a singleplayer game, exactly like the vanilla Game Menu. */
    override fun isPauseScreen(): Boolean = true

    /** Esc / Resume: play the exit spring first; a second Esc while it plays closes at once. */
    override fun onClose() = requestClose()

    internal fun requestClose() {
        userClosed = true
        if (closing) finishClose() else closing = true
    }

    internal fun finishClose() {
        userClosed = true
        if (client.screen === this) client.schedule { if (client.screen === this) closeNow() }
    }

    private fun closeNow() {
        super.onClose()
        client.mouseHandler.grabMouse()
    }

    override fun drawsPanorama(): Boolean = false

    /** The live world, blurred as the panel arrives (the blur radius grows with the open spring). */
    override fun blurAlpha(): Float = (BLUR_OVERRIDE_PAUSE ?: 1f) * appear.coerceIn(0f, 1f)

    override fun extractBeneathBlur(ctx: GuiGraphics): Boolean = false

    override fun densityScale(): Float = dev.toprak.vesper.ui.VesperDensity.of(client)

    override val drawsControllerFocusRing: Boolean get() = false
}

/** -Dvesper.pause.blur=<0..1> overrides the pause blur for perf measurements. */
private val BLUR_OVERRIDE_PAUSE: Float? = System.getProperty("vesper.pause.blur")?.toFloatOrNull()
