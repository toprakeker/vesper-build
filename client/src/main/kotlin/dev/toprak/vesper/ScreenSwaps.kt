package dev.toprak.vesper

import dev.toprak.vesper.dev.Harness
import dev.toprak.vesper.ui.create.VesperCreateWorldScreen
import dev.toprak.vesper.ui.servers.VesperServersScreen
import dev.toprak.vesper.ui.settings.VesperSettingsScreen
import dev.toprak.vesper.ui.worlds.VesperWorldsScreen
import net.fabricmc.fabric.api.client.screen.v1.ScreenEvents
import net.fabricmc.fabric.api.client.screen.v1.Screens
import net.minecraft.client.Minecraft
import net.minecraft.client.gui.components.AbstractWidget
import net.minecraft.client.gui.components.Button
import net.minecraft.client.gui.components.Tooltip
import net.minecraft.client.gui.screens.Screen
import net.minecraft.client.gui.screens.TitleScreen
import net.minecraft.client.gui.screens.multiplayer.JoinMultiplayerScreen
import net.minecraft.client.gui.screens.options.OptionsScreen
import net.minecraft.client.gui.screens.worldselection.CreateWorldScreen
import net.minecraft.client.gui.screens.worldselection.SelectWorldScreen
import net.minecraft.network.chat.Component
import java.util.Collections
import java.util.WeakHashMap

/**
 * Vesper's replacements for the vanilla Select World, Create New World, Multiplayer and Options screens. Same
 * mixin-free pattern as the title and pause screens: Fabric's AFTER_INIT sees the exact vanilla class, hides its
 * widgets for the one frame it is visible, and queues the swap on the client thread. Nothing is swapped when:
 * - the config switch for that screen is off, or the harness runs in vanilla mode, or PolyCompose UI is disabled;
 * - the screen was opened on purpose as the classic one (every Vesper page has a "Classic" entry);
 * - Poly+'s own lobby menu is on (Worlds/Servers: Poly+ has its own play tabs; Vesper steps aside);
 * - the Vesper page closed itself 3 times right after opening (circuit breaker, for this session).
 * Subclasses from other mods are never touched: the class must match exactly.
 *
 * Also owns the "Vesper menu" button on the classic title screen.
 */
object ScreenSwaps {
    enum class Kind(val label: String) { WORLDS("worlds"), CREATE("create world"), SERVERS("servers"), SETTINGS("settings") }

    private val classic: MutableSet<Screen> = Collections.newSetFromMap(WeakHashMap())
    private val failures = HashMap<Kind, Int>()
    private val lastOpen = HashMap<Kind, Long>()
    private val broken = HashSet<Kind>()

    fun init() {
        ScreenEvents.AFTER_INIT.register { mc, screen, _, _ -> runCatching { onInit(mc, screen) }.onFailure { Vesper.log.warn("Vesper screen swap failed", it) } }
    }

    /** Opens [s] as the deliberate classic (vanilla) screen: it stays vanilla while it is open. */
    fun <T : Screen> classic(s: T): T { classic += s; return s }

    /** Lets a screen be swapped again (the settings hub's hidden OptionsScreen, once its buttons are read). */
    fun unclassic(s: Screen) { classic -= s }

    /** Vanilla screens need a parent; a missing one means "the title screen" (which becomes the Vesper menu). */
    fun parentOr(p: Screen?): Screen = p ?: TitleScreen()

    fun enabled(kind: Kind): Boolean {
        if (kind in broken || Harness.forceVanilla) return false
        if (System.getProperty("polycompose.ui.disable") != null) return false
        val on = when (kind) {
            Kind.WORLDS -> VesperConfig.worldsScreen
            Kind.CREATE -> VesperConfig.createWorldScreen
            Kind.SERVERS -> VesperConfig.serversScreen
            Kind.SETTINGS -> VesperConfig.settingsScreen
        }
        if (!on) return false
        // Poly+ shows its own Singleplayer/Multiplayer tabs in its lobby: leave those flows to it
        if ((kind == Kind.WORLDS || kind == Kind.SERVERS) && PolyPlusCompat.shouldDefer()) return false
        return true
    }

    // Entry points used by the Vesper menu / pages: ours when enabled, vanilla otherwise.
    fun worlds(parent: Screen?): Screen = if (enabled(Kind.WORLDS)) VesperWorldsScreen(parent) else SelectWorldScreen(parentOr(parent))
    fun servers(parent: Screen?): Screen = if (enabled(Kind.SERVERS)) VesperServersScreen(parent) else JoinMultiplayerScreen(parentOr(parent))
    fun settings(parent: Screen?): Screen = if (enabled(Kind.SETTINGS)) VesperSettingsScreen(parent) else OptionsScreen(parentOr(parent), Minecraft.getInstance().options)

    private fun onInit(mc: Minecraft, screen: Screen) {
        if (screen is TitleScreen) { addVesperButton(mc, screen); return }
        if (screen in classic) return
        val make: (() -> Screen)? = when (screen.javaClass) {
            SelectWorldScreen::class.java -> if (enabled(Kind.WORLDS)) ({ VesperWorldsScreen((screen as SelectWorldScreen).lastScreen) }) else null
            JoinMultiplayerScreen::class.java -> if (enabled(Kind.SERVERS)) ({ VesperServersScreen((screen as JoinMultiplayerScreen).lastScreen) }) else null
            OptionsScreen::class.java -> if (enabled(Kind.SETTINGS)) ({ VesperSettingsScreen((screen as OptionsScreen).lastScreen) }) else null
            CreateWorldScreen::class.java -> if (enabled(Kind.CREATE)) ({ VesperCreateWorldScreen(screen as CreateWorldScreen) }) else null
            else -> null
        }
        if (make == null) return
        // the vanilla screen is on screen for one frame before the queued swap: keep that frame empty
        runCatching { Screens.getButtons(screen).forEach { it.visible = false } }
        mc.schedule { if (mc.screen === screen) runCatching { mc.setScreen(make()) }.onFailure { Vesper.log.warn("Couldn't open the Vesper screen; keeping vanilla", it); classic += screen; screen.init(screen.width, screen.height) } }
    }

    fun opened(kind: Kind) { lastOpen[kind] = System.nanoTime() }

    fun removed(kind: Kind, byUser: Boolean) {
        if (byUser) { failures[kind] = 0; return }
        if (System.nanoTime() - (lastOpen[kind] ?: 0L) < 1_500_000_000L) {
            val n = (failures[kind] ?: 0) + 1
            failures[kind] = n
            if (n >= 3 && broken.add(kind)) Vesper.log.error("Vesper {} screen closed itself {} times right after opening; using the vanilla screen for this session", kind.label, n)
        }
    }

    // ---- classic title screen: a clearly visible way back to the Vesper menu

    private fun addVesperButton(mc: Minecraft, screen: TitleScreen) {
        // only on a title screen that stays vanilla (classic chosen / main menu switched off)
        if (!Vesper.canOfferMenu() || Vesper.shouldReplace(screen)) return
        val w = 104; val h = 20
        val widgets = Screens.getButtons(screen)
        // top-right first (clear of the vanilla column), then top-left, then under the lowest centre button
        val centreBottom = widgets.filter { it.x < screen.width / 2 && it.x + it.width > screen.width / 2 }.maxOfOrNull { it.y + it.height } ?: (screen.height / 4 + 120)
        val candidates = listOf(
            screen.width - w - 6 to 6,
            6 to 6,
            screen.width / 2 - w / 2 to centreBottom + 6,
            screen.width - w - 6 to screen.height - h - 16,
        )
        val (x, y) = candidates.firstOrNull { (cx, cy) -> widgets.none { it.visible && overlaps(it, cx, cy, w, h) } } ?: candidates.first()
        val button = Button.builder(Component.literal("✦ Vesper menu")) { Vesper.backToVesperMenu(mc) }
            .bounds(x, y, w, h)
            .tooltip(Tooltip.create(Component.literal("Switch back to the Vesper main menu (remembered)")))
            .build()
        widgets.add(button)
        Harness.classicButton(x + w / 2, y + h / 2, screen)
    }

    private fun overlaps(wd: AbstractWidget, x: Int, y: Int, w: Int, h: Int) =
        x < wd.x + wd.width && x + w > wd.x && y < wd.y + wd.height && y + h > wd.y
}
