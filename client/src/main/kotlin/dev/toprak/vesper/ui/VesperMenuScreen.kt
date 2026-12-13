package dev.toprak.vesper.ui

import androidx.compose.runtime.Composable
import androidx.compose.ui.unit.dp
import dev.toprak.vesper.ScreenSwaps
import dev.toprak.vesper.Vesper
import dev.toprak.vesper.VesperConfig
import dev.toprak.vesper.dev.Harness
import dev.toprak.vesper.media.SystemMedia
import dev.toprak.vesper.net.NetworkCard
import dev.toprak.vesper.net.NetworkStatus
import dev.toprak.vesper.net.QuickJoin
import net.fabricmc.loader.api.FabricLoader
import net.minecraft.client.gui.GuiGraphics
import net.minecraft.client.gui.screens.Screen
import net.minecraft.client.gui.screens.worldselection.CreateWorldScreen
import net.minecraft.client.gui.screens.worldselection.SelectWorldScreen
import org.polyfrost.compose.host.ComposeOptions
import org.polyfrost.compose.host.FocusRingStyle
import org.polyfrost.compose.minecraft.screen.ComposeScreen

/** Options shared by every Vesper Compose surface: motion settings and the blue focus ring. */
object VesperOptions : ComposeOptions() {
    override val reducedMotion: Boolean get() = VesperConfig.reducedMotion
    override val animationScale: Float get() = Harness.animationScale
    override val focusRing: FocusRingStyle = FocusRingStyle(
        color = VesperTokens.Color_.focus,
        halo = VesperTokens.Color_.bgDeep.copy(alpha = 0.6f),
        width = 2.dp,
        gap = 2.dp,
        cornerRadius = VesperTokens.Radius.md,
    )
}

/** -Dvesper.blur=<0..1> overrides the menu blur for perf measurements. */
private val BLUR_OVERRIDE: Float? = System.getProperty("vesper.blur")?.toFloatOrNull()

/** Perf switches for measurements only (-Dvesper.perf.noshadow=true / nobackdrop=true). */
internal object Perf {
    val noShadow = System.getProperty("vesper.perf.noshadow") == "true"
    val noBackdrop = System.getProperty("vesper.perf.nobackdrop") == "true"
}

class VesperMenuScreen : ComposeScreen(RenderMode.ON_DEMAND, VesperOptions) {

    val actions = object : MenuActions {
        override fun singleplayer() = go { ScreenSwaps.worlds(this@VesperMenuScreen) }
        override fun multiplayer() = go { ScreenSwaps.servers(this@VesperMenuScreen) }
        override fun settings() = go { ScreenSwaps.settings(this@VesperMenuScreen) }
        override fun quit() = client.schedule { client.stop() }
        override fun classic() = client.schedule { Vesper.openClassic(client) }
        override val hasMods: Boolean = FabricLoader.getInstance().isModLoaded("modmenu")
        override fun mods() = go {
            Class.forName("com.terraformersmc.modmenu.gui.ModsScreen").getConstructor(Screen::class.java)
                .newInstance(this@VesperMenuScreen) as Screen
        }
        override fun join(card: NetworkCard) = client.schedule { QuickJoin.join(this@VesperMenuScreen, card) }
        override fun createWorld() = client.schedule {
            runCatching { CreateWorldScreen.openFresh(client) { client.setScreen(this@VesperMenuScreen) } }
                .onFailure { Vesper.log.warn("Couldn't open world creation", it) }
        }
        override fun continueWorld(id: String) = client.schedule {
            runCatching { client.createWorldOpenFlows().openWorld(id) { client.setScreen(this@VesperMenuScreen) } }
                .onFailure { Vesper.log.warn("Couldn't open world {}", id, it); client.setScreen(SelectWorldScreen(this@VesperMenuScreen)) }
        }
    }

    /** Navigation happens after the current Compose frame, never inside it. */
    private inline fun go(crossinline make: () -> Screen) {
        client.schedule {
            runCatching { make() }.onSuccess { client.setScreen(it) }
                .onFailure { Vesper.log.warn("Couldn't open screen", it) }
        }
    }

    @Composable
    override fun compose() {
        VesperMenu(actions, client)
    }

    override fun init() {
        super.init()
        NetworkStatus.start()
        if (VesperConfig.musicWidget) SystemMedia.start()
        Harness.menuInit(this)
    }

    override fun removed() {
        super.removed()
        SystemMedia.stop()
        Vesper.menuRemoved()
    }

    // The title screen never closes on Esc.
    override fun shouldCloseOnEsc(): Boolean = false

    override fun drawsPanorama(): Boolean = false

    /** Our panorama goes under PolyCompose's blur stratum, so it gets the game's menu blur on top. */
    override fun extractBeneathBlur(ctx: GuiGraphics): Boolean {
        VesperPanorama.render(client)
        return false
    }

    /** Part blur: the world stays readable (Poly+'s lobby keeps it sharp), but text over it stays calm. */
    /**
     * Sharp world by default, like Poly+'s lobby (and ~3 ms cheaper per 1080p frame on a software renderer);
     * "Blur the background" brings back a partial blur so text over the world stays calm.
     */
    override fun blurAlpha(): Float = BLUR_OVERRIDE ?: if (VesperConfig.backgroundBlur) 0.6f else 0f

    /** One layout for every window size: the design canvas is ~1280x720 dp at 1080p and never under ~948x533. */
    override fun densityScale(): Float {
        val h = client.window.height.coerceAtLeast(1)
        return (h / 720f).coerceIn(0.9f, 2.5f)
    }

    override val drawsControllerFocusRing: Boolean get() = false
}