package dev.toprak.vesper

import dev.toprak.vesper.dev.Harness
import dev.toprak.vesper.media.SystemMedia
import dev.toprak.vesper.net.NetworkStatus
import dev.toprak.vesper.net.QuickJoin
import dev.toprak.vesper.ui.VesperMenuScreen
import dev.toprak.vesper.ui.VesperPauseScreen
import net.fabricmc.fabric.api.client.screen.v1.Screens
import net.minecraft.client.gui.screens.PauseScreen
import net.fabricmc.api.ClientModInitializer
import net.fabricmc.fabric.api.client.event.lifecycle.v1.ClientLifecycleEvents
import net.fabricmc.fabric.api.client.event.lifecycle.v1.ClientTickEvents
import net.fabricmc.fabric.api.client.screen.v1.ScreenEvents
import net.minecraft.client.Minecraft
import net.minecraft.client.gui.screens.TitleScreen
import org.slf4j.Logger
import org.slf4j.LoggerFactory
import java.lang.ref.WeakReference

/**
 * Vesper client core. The title screen and the Game Menu (pause screen) are replaced without any mixin: Fabric's
 * ScreenEvents.AFTER_INIT sees the vanilla TitleScreen / PauseScreen and the swap is queued on the client thread
 * (never re-entering setScreen). Both have a circuit breaker that falls back to vanilla for the session.
 */
object Vesper : ClientModInitializer {
    val log: Logger = LoggerFactory.getLogger("Vesper")

    /** A TitleScreen the player explicitly asked for ("Classic menu"): left alone while it is open. */
    private var classic = WeakReference<TitleScreen>(null)
    private var deferLogged = false

    // circuit breaker: if the Vesper menu keeps dying right after opening, stop replacing for this session
    private var lastOpen = 0L
    private var quickFailures = 0
    private var brokenThisSession = false

    // the same for the pause menu
    private var classicPause = WeakReference<PauseScreen>(null)
    private var pauseDeferLogged = false
    private var lastPauseOpen = 0L
    private var pauseFailures = 0
    private var pauseBroken = false

    override fun onInitializeClient() {
        val t0 = System.nanoTime()
        VesperConfig // registers the OneConfig page
        QuickJoin.init()
        ScreenSwaps.init()
        MenuGuard.init()
        FirstRun.init()
        ScreenEvents.AFTER_INIT.register { mc, screen, _, _ ->
            if (screen is TitleScreen && shouldReplace(screen)) {
                mc.schedule { if (mc.screen === screen) open(mc) }
            }
            if (screen is PauseScreen && shouldReplacePause(screen)) {
                // the vanilla menu is on screen for one frame before the queued swap: keep that frame to the
                // blurred world (its widgets hidden) so nothing flashes
                runCatching { Screens.getButtons(screen).forEach { it.visible = false } }
                mc.schedule { if (mc.screen === screen) mc.setScreen(VesperPauseScreen()) }
            }
        }
        ClientTickEvents.END_CLIENT_TICK.register { mc ->
            val onMenu = mc.screen is VesperMenuScreen
            if (onMenu) NetworkStatus.tick(VesperConfig.livePing) else NetworkStatus.stop()
        }
        ClientLifecycleEvents.CLIENT_STOPPING.register { SystemMedia.shutdown() }
        Harness.init()
        dev.toprak.vesper.dev.Suite.init()
        // VesperConfig (Right Shift, mixin-free) and the account switcher
        dev.toprak.vesper.vconfig.VesperConfigUi.init()
        runCatching { dev.toprak.vesper.blur.MotionBlur.init() }.onFailure { log.error("Motion blur couldn't register", it) }
        log.info("Vesper {} ready in {} ms (PolyCompose UI, Poly+ loaded: {})",
            version(), (System.nanoTime() - t0) / 1_000_000, PolyPlusCompat.loaded)
    }

    fun version(): String = net.fabricmc.loader.api.FabricLoader.getInstance().getModContainer("vesper")
        .map { it.metadata.version.friendlyString }.orElse("dev")

    internal fun shouldReplace(screen: TitleScreen): Boolean {
        if (brokenThisSession || classic.get() === screen) return false
        if (Harness.forceVanilla) return false
        if (!VesperConfig.mainMenu) return false
        if (System.getProperty("polycompose.ui.disable") != null) return false
        if (PolyPlusCompat.shouldDefer()) {
            if (!deferLogged) { log.info("Poly+ main menu is on: Vesper defers to it and leaves the title screen alone"); deferLogged = true }
            return false
        }
        return true
    }

    fun open(mc: Minecraft) {
        lastOpen = System.nanoTime()
        NetworkStatus.start()
        mc.setScreen(VesperMenuScreen())
    }

    /**
     * Called by the menu when it is removed; detects a scene that fails on open. [byPlayer]: the player left it on
     * purpose (0.5.3 counted a quick click on Continue / Worlds / Settings as a failure too, so three fast clicks
     * after leaving worlds switched the session to the vanilla title screen).
     */
    /** Another mod's screen pushed the menu away (not a crash): that close does not count for the breaker. */
    fun foreignReplacedMenu() { quickFailures = 0 }

    fun menuRemoved(byPlayer: Boolean = false) {
        if (byPlayer) { quickFailures = 0; return }
        if (System.nanoTime() - lastOpen < 1_500_000_000L) {
            if (++quickFailures >= 3) {
                brokenThisSession = true
                log.error("Vesper menu closed itself {} times right after opening; using the vanilla title screen for this session", quickFailures)
            }
        } else quickFailures = 0
    }

    private fun shouldReplacePause(screen: PauseScreen): Boolean {
        // F3+Esc opens a pause screen without the menu: leave that one alone
        if (!screen.showsPauseMenu()) return false
        if (pauseBroken || classicPause.get() === screen) return false
        if (Harness.forceVanilla) return false
        if (!VesperConfig.pauseMenu) return false
        if (System.getProperty("polycompose.ui.disable") != null) return false
        if (PolyPlusCompat.shouldDeferPause()) {
            if (!pauseDeferLogged) { log.info("Poly+ pause screen style is not vanilla: Vesper defers to it and leaves the Game Menu alone"); pauseDeferLogged = true }
            return false
        }
        return true
    }

    fun pauseOpened() { lastPauseOpen = System.nanoTime() }

    /** A pause menu that keeps closing itself right after opening (not by the player) falls back to vanilla. */
    fun pauseRemoved(byPlayer: Boolean) {
        if (byPlayer) { pauseFailures = 0; return }
        if (System.nanoTime() - lastPauseOpen < 1_500_000_000L) {
            if (++pauseFailures >= 3) {
                pauseBroken = true
                log.error("Vesper pause menu closed itself {} times right after opening; using the vanilla Game Menu for this session", pauseFailures)
            }
        }
    }

    fun openClassicPause(mc: Minecraft) {
        val p = PauseScreen(true)
        classicPause = WeakReference(p)
        mc.setScreen(p)
    }

    /** "Classic menu": the vanilla title screen, remembered (config) until its "Vesper menu" button is used. */
    fun openClassic(mc: Minecraft) {
        if (!Harness.enabled) runCatching { VesperConfig.mainMenu = false; VesperConfig.save() }
        val t = TitleScreen()
        classic = WeakReference(t)
        mc.setScreen(t)
    }

    /** True when the classic title screen may offer the way back (the Vesper menu would actually open). */
    fun canOfferMenu(): Boolean =
        !brokenThisSession && !Harness.forceVanilla && System.getProperty("polycompose.ui.disable") == null && !PolyPlusCompat.shouldDefer()

    /** The classic title screen's "Vesper menu" button: back to the Vesper menu, and remember it. */
    fun backToVesperMenu(mc: Minecraft) {
        runCatching { VesperConfig.mainMenu = true; if (!Harness.enabled) VesperConfig.save() }
        classic = WeakReference(null)
        mc.schedule { open(mc) }
    }
}