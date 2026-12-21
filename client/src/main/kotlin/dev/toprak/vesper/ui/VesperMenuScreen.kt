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

/** The "Mods" destination: Mod Menu's screen if installed, else VesperConfig on its Mods page (back = [parent]). */
fun modsScreen(parent: Screen): Screen =
    if (FabricLoader.getInstance().isModLoaded("modmenu")) runCatching {
        Class.forName("com.terraformersmc.modmenu.gui.ModsScreen").getConstructor(Screen::class.java).newInstance(parent) as Screen
    }.getOrElse { dev.toprak.vesper.vconfig.VcScreen(parent = parent) }
    else dev.toprak.vesper.vconfig.VcScreen(parent = parent)

/**
 * Density of every Vesper screen: one ~1280x720 dp design canvas scaled to the window height (the layout Toprak tuned
 * at GUI scale 3, 1080p), then nudged by the player's own GUI scale around that reference (square root, 0.75-1.2x).
 * 0.5.2 ignored GUI scale completely, so a player who picks a bigger (or smaller) GUI for readability got the same
 * size on every Vesper page while vanilla and other mods' screens changed. GUI 3 (and the largest scale a small
 * window allows) keeps exactly the old size.
 */
object VesperDensity {
    fun of(mc: net.minecraft.client.Minecraft, min: Float = 0.9f): Float {
        val w = mc.window
        val max = runCatching { w.calculateScale(0, mc.isEnforceUnicode) }.getOrDefault(3)
        return forWindow(w.height, w.guiScale.toInt(), max, min)
    }

    /** [heightPx] window height, [guiScale] the scale in use, [maxScale] the largest this window allows (= Auto). */
    fun forWindow(heightPx: Int, guiScale: Int, maxScale: Int, min: Float = 0.9f): Float {
        val base = heightPx.coerceAtLeast(1) / 720f
        val ref = minOf(3, maxScale.coerceAtLeast(1)).toFloat()
        val f = kotlin.math.sqrt(guiScale.coerceAtLeast(1) / ref).coerceIn(0.75f, 1.2f)
        return (base * f).coerceIn(min, 2.5f)
    }
}

/** -Dvesper.blur=<0..1> overrides the menu blur for perf measurements. */
private val BLUR_OVERRIDE: Float? = System.getProperty("vesper.blur")?.toFloatOrNull()

/** Perf switches for measurements only (-Dvesper.perf.noshadow=true / nobackdrop=true). */
internal object Perf {
    val noShadow = System.getProperty("vesper.perf.noshadow") == "true"
    val noBackdrop = System.getProperty("vesper.perf.nobackdrop") == "true"
}

class VesperMenuScreen : ComposeScreen(RenderMode.ON_DEMAND, VesperOptions) {

    /** Set by every deliberate way out (a button, the account pill, Right Shift), so the breaker only counts failures. */
    internal var navigating = false

    val actions = object : MenuActions {
        override fun singleplayer() = go { ScreenSwaps.worlds(this@VesperMenuScreen) }
        override fun multiplayer() = go { ScreenSwaps.servers(this@VesperMenuScreen) }
        override fun settings() = go { ScreenSwaps.settings(this@VesperMenuScreen) }
        override fun quit() { navigating = true; client.schedule { client.stop() } }
        override fun classic() { navigating = true; client.schedule { Vesper.openClassic(client) } }
        // the screen another mod showed as its main menu, which Vesper replaced ("Always use Vesper main menu")
        override val hasOther: Boolean = dev.toprak.vesper.MenuGuard.other != null
        override fun other() { navigating = true; client.schedule { dev.toprak.vesper.MenuGuard.openOther(client) } }
        // Mods: Mod Menu's list when it is installed, otherwise VesperConfig's (every OneConfig / Mod Menu config)
        override val hasMods: Boolean = true
        override fun mods() = go { modsScreen(this@VesperMenuScreen) }
        override fun join(card: NetworkCard) { navigating = true; client.schedule { QuickJoin.join(this@VesperMenuScreen, card) } }
        override fun createWorld() { navigating = true; client.schedule {
            runCatching { CreateWorldScreen.openFresh(client) { client.setScreen(this@VesperMenuScreen) } }
                .onFailure { Vesper.log.warn("Couldn't open world creation", it) }
        } }
        override fun continueWorld(id: String) { navigating = true; client.schedule {
            runCatching { client.createWorldOpenFlows().openWorld(id) { client.setScreen(this@VesperMenuScreen) } }
                .onFailure { Vesper.log.warn("Couldn't open world {}", id, it); client.setScreen(SelectWorldScreen(this@VesperMenuScreen)) }
        } }
    }

    /** Navigation happens after the current Compose frame, never inside it. */
    private inline fun go(crossinline make: () -> Screen) {
        navigating = true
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
        Vesper.menuRemoved(navigating)
        navigating = false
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
    override fun densityScale(): Float = VesperDensity.of(client)

    override val drawsControllerFocusRing: Boolean get() = false
}