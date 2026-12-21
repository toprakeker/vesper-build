package dev.toprak.vesper.ui.kit

import dev.toprak.vesper.ScreenSwaps
import dev.toprak.vesper.Vesper
import dev.toprak.vesper.ui.VesperMenuScreen
import dev.toprak.vesper.ui.VesperOptions
import dev.toprak.vesper.ui.VesperPanorama
import net.fabricmc.loader.api.FabricLoader
import net.minecraft.client.gui.GuiGraphics
import net.minecraft.client.gui.screens.Screen
import net.minecraft.client.gui.screens.TitleScreen
import org.polyfrost.compose.minecraft.screen.ComposeScreen

/**
 * Base for the Vesper sub-pages (Worlds, Servers, Settings, Create world). Same host setup as the main menu: our
 * panorama under PolyCompose's blur stratum on the title side, the live world blurred when opened in game, one
 * ~1280x720 dp design canvas. Navigation always happens after the current Compose frame ([go], [back]).
 *
 * [kind] feeds [ScreenSwaps]' circuit breaker: a page that keeps closing itself right after opening (not by the
 * player or our own navigation) makes the vanilla screen come back for the rest of the session.
 */
abstract class VesperPage(val parent: Screen?, val kind: ScreenSwaps.Kind) : ComposeScreen(RenderMode.ON_DEMAND, VesperOptions) {

    /** Set by every deliberate navigation, so the breaker only counts closes nobody asked for. */
    private var navigated = false

    /** A dialog (or other overlay) that Esc should close before the page itself; returns true if it closed one. */
    var dismissOverlay: (() -> Boolean)? = null

    val inWorld: Boolean get() = client.level != null

    val pageNav = object : PageNav {
        override val pages: List<PageId>?
            get() = if (inWorld) null else buildList {
                add(PageId.PLAY); add(PageId.WORLDS); add(PageId.SERVERS); add(PageId.MODS); add(PageId.SETTINGS)
            }
        override fun open(page: PageId) = go { pageScreen(page) }
    }

    /** Where Play / a sibling page lives: siblings share this page's parent, so Back always returns to the menu. */
    private fun pageScreen(page: PageId): Screen {
        val root = parent
        return when (page) {
            PageId.PLAY -> dev.toprak.vesper.MenuGuard.menuFor(root?.takeIf { it is VesperMenuScreen || it is TitleScreen }) ?: VesperMenuScreen()
            PageId.WORLDS -> ScreenSwaps.worlds(root)
            PageId.SERVERS -> ScreenSwaps.servers(root)
            PageId.SETTINGS -> ScreenSwaps.settings(root)
            PageId.MODS -> dev.toprak.vesper.ui.modsScreen(this)
        }
    }

    fun go(make: () -> Screen?) {
        navigated = true
        client.schedule {
            runCatching { make() }.onSuccess { client.setScreen(it) }
                .onFailure { Vesper.log.warn("Couldn't open screen", it) }
        }
    }

    /** Runs [action] on the client thread after this frame (world/server actions that open their own screens). */
    fun later(action: () -> Unit) {
        navigated = true
        client.schedule { runCatching(action).onFailure { Vesper.log.warn("Vesper page action failed", it) } }
    }

    open fun back() = go { dev.toprak.vesper.MenuGuard.menuFor(parent) }

    override fun onClose() {
        if (dismissOverlay?.invoke() == true) return
        back()
    }

    override fun init() {
        super.init()
        ScreenSwaps.opened(kind)
    }

    override fun removed() {
        super.removed()
        ScreenSwaps.removed(kind, navigated)
        navigated = false
    }

    override fun drawsPanorama(): Boolean = false

    override fun extractBeneathBlur(ctx: GuiGraphics): Boolean {
        if (!inWorld) VesperPanorama.render(client)
        return false
    }

    /** Lists sit on glass over the world: a partial blur keeps them calm (full blur over a live world). */
    override fun blurAlpha(): Float = if (inWorld) 1f else 0.55f

    override fun densityScale(): Float = dev.toprak.vesper.ui.VesperDensity.of(client)

    /**
     * Keeps a singleplayer world paused like the vanilla screens these pages replace (Options from the pause menu).
     * PolyCompose's ComposeScreen answers false, so 0.5.3's settings hub let the world run on behind it.
     */
    override fun isPauseScreen(): Boolean = true

    override val drawsControllerFocusRing: Boolean get() = false
}
