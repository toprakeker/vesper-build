package dev.toprak.vesper

import dev.toprak.vesper.dev.Harness
import dev.toprak.vesper.ui.VesperMenuScreen
import net.fabricmc.fabric.api.client.event.lifecycle.v1.ClientTickEvents
import net.fabricmc.fabric.api.client.screen.v1.ScreenEvents
import net.fabricmc.fabric.api.client.screen.v1.ScreenKeyboardEvents
import net.fabricmc.fabric.api.client.screen.v1.ScreenMouseEvents
import net.minecraft.client.Minecraft
import net.minecraft.client.gui.screens.AlertScreen
import net.minecraft.client.gui.screens.ConfirmScreen
import net.minecraft.client.gui.screens.ConnectScreen
import net.minecraft.client.gui.screens.DisconnectedScreen
import net.minecraft.client.gui.screens.GenericMessageScreen
import net.minecraft.client.gui.screens.LevelLoadingScreen
import net.minecraft.client.gui.screens.ProgressScreen
import net.minecraft.client.gui.screens.Screen
import net.minecraft.client.gui.screens.TitleScreen
import java.lang.ref.WeakReference

/**
 * "Always use Vesper main menu": Vesper's menu wins over another mod that shows its own screen in place of the
 * title screen. Mixin-free and generic (no knowledge of any particular mod): it watches which screens open
 * (Fabric's BEFORE_INIT, in open order) and takes a FOREIGN screen (not vanilla, not Vesper) back to the Vesper menu
 * when that screen is being shown AS the main menu, i.e. while no world is loaded and
 * - the game is starting (until the first screen after loading settles), or
 * - it opened within [WINDOW_TICKS] of a "the game wants the main menu" moment (a world was left, a TitleScreen
 *   opened, the Vesper menu opened) with no click or key press since that moment, or
 * - it replaced the title screen itself or a disconnect/loading/saving screen (the way back to the title), or it
 *   replaced the Vesper menu while nothing was clicked or pressed since that menu opened.
 * Screens the player opens (a click or key press on the menu or its pages) are never touched, nor the screen the
 * menu's "Other menu" button opens (the replaced screen, kept as a reference). Loop guard: at most 3 take-overs a
 * second and 8 in 30 s, then it stops for the session (one log line), so two menu mods never ping-pong.
 */
object MenuGuard {
    private const val WINDOW_TICKS = 100
    private const val INPUT_TICKS = 20

    private var tick = 0L
    private var seq = 0L
    private var booting = true
    private var bootQuietTicks = 0
    private var armSeq = -1L
    private var armTick = Long.MIN_VALUE / 2
    private var inputSeq = -1L
    private var inputTick = Long.MIN_VALUE / 2
    private var hadWorld = false
    private var menuSeq = -1L
    private const val SETTLE_TICKS = 3
    private var pending = WeakReference<Screen>(null)
    private var pendingReason = ""
    private var pendingTick = 0L

    private var current = WeakReference<Screen>(null)
    private var allowed = WeakReference<Screen>(null)
    private val swaps = ArrayDeque<Long>()
    private var stopped = false

    /** The screen Vesper took the menu back from (strong: the "Other menu" button reopens it). */
    var other: Screen? = null
        private set

    fun init() {
        ScreenEvents.BEFORE_INIT.register { mc, screen, _, _ ->
            runCatching { opening(mc, screen) }.onFailure { Vesper.log.warn("Vesper main-menu guard failed", it) }
        }
        ScreenEvents.AFTER_INIT.register { _, screen, _, _ ->
            // a click or key press on any screen = the player chose what opens next
            ScreenMouseEvents.beforeMouseClick(screen).register { _, _ -> input() }
            ScreenKeyboardEvents.beforeKeyPress(screen).register { _, _ -> input() }
        }
        ClientTickEvents.END_CLIENT_TICK.register { mc -> runCatching { tick(mc) } }
    }

    /** The guard does anything at all: the setting is on and the Vesper menu would actually open. */
    fun active(): Boolean =
        VesperConfig.alwaysVesperMenu && VesperConfig.mainMenu && !stopped && Vesper.canOfferMenu() && !Harness.forceVanilla

    /** A player action (click, key, or a deliberate Vesper navigation): what opens next is the player's choice. */
    fun input() { inputSeq = ++seq; inputTick = tick }

    private fun arm() { armSeq = ++seq; armTick = tick }
    private fun disarm() { booting = false; armTick = Long.MIN_VALUE / 2; dbg("disarm") }

    private fun noWorld(mc: Minecraft) = mc.level == null && mc.connection == null

    private fun tick(mc: Minecraft) {
        tick++
        if (hadWorld && mc.level == null) arm()
        hadWorld = mc.level != null
        pending.get()?.let { p ->
            if (mc.screen !== p) { dbg("gone before take-over: now ${mc.screen?.javaClass?.name}"); pending = WeakReference(null) }
            else if (tick >= pendingTick) { pending = WeakReference(null); takeOver(mc, p, pendingReason) }
        }
        // start-up lasts until the loading overlay is gone and the first screen sat there for a while
        if (booting) {
            if (mc.overlay == null && mc.screen != null) { if (++bootQuietTicks > WINDOW_TICKS) booting = false } else bootQuietTicks = 0
        }
    }

    private val debug = System.getProperty("vesper.menuguard.debug") == "true"
    private fun dbg(msg: String) { if (debug) Vesper.log.info("[menuguard] {} | {}", msg, debugState()) }

    private fun opening(mc: Minecraft, screen: Screen) {
        // Screen.init also runs for helper screens that never become the current one (the title screen inits its
        // Realms notifications screen, some mods init wrapper screens): only the screen being set counts
        if (mc.screen !== screen) return
        if (current.get() === screen) return // re-init (resize) of the screen already open
        val prev = current.get()
        dbg("open ${screen.javaClass.name} prev=${prev?.javaClass?.name} input=$inputSeq arm=$armSeq menu=$menuSeq level=${mc.level != null} conn=${mc.connection != null} active=${active()}")
        current = WeakReference(screen)
        if (hadWorld && mc.level == null) { arm(); hadWorld = false }
        when {
            screen is VesperMenuScreen -> { arm(); menuSeq = seq; return }
            screen is TitleScreen -> { arm(); return }
            flow(screen) -> return
            !foreign(screen) -> { disarm(); return }
        }
        // a foreign screen
        if (screen === allowed.get() || !noWorld(mc) || !active()) { disarm(); return }
        val chosen = inputSeq > armSeq && tick - inputTick <= INPUT_TICKS
        val reason = when {
            prev is TitleScreen -> "replaced the title screen"
            // nothing pressed since the Vesper menu opened: no player chose this screen
            prev is VesperMenuScreen && inputSeq < menuSeq -> "replaced the Vesper menu"
            prev != null && flow(prev) && prev !is ConfirmScreen && prev !is AlertScreen -> "opened after ${prev.javaClass.simpleName}"
            chosen -> null
            booting -> "opened at start-up"
            tick - armTick <= WINDOW_TICKS -> if (prev is VesperMenuScreen) "replaced the Vesper menu" else "opened as the main menu"
            else -> null
        }
        dbg("foreign ${screen.javaClass.name} chosen=$chosen reason=$reason")
        if (reason == null) { disarm(); return }
        // settle first: a screen that closes itself again within a few ticks (a mod's transient popup) is left alone
        pending = WeakReference(screen); pendingReason = reason; pendingTick = tick + SETTLE_TICKS
    }

    private fun takeOver(mc: Minecraft, screen: Screen, reason: String) {
        if (!active() || !noWorld(mc)) { dbg("take-over skipped active=${active()} level=${mc.level != null}"); return }
        val now = System.nanoTime()
        while (swaps.isNotEmpty() && swaps.first() < now - 30_000_000_000L) swaps.removeFirst()
        if (swaps.count { it > now - 1_000_000_000L } >= 3 || swaps.size >= 8) {
            stopped = true
            Vesper.log.warn("Vesper main menu: {} keeps replacing it ({} take-overs in 30 s); leaving the main menu to it for this session",
                screen.javaClass.name, swaps.size)
            return
        }
        swaps.addLast(now)
        other = screen
        Vesper.log.info("Vesper main menu took over from {} ({})", screen.javaClass.name, reason)
        Vesper.foreignReplacedMenu()
        Vesper.open(mc)
    }

    /** "Other menu": the screen Vesper replaced, opened on purpose (it stays while the player uses it). */
    fun openOther(mc: Minecraft) {
        val s = other ?: return
        input()
        allowed = WeakReference(s)
        mc.setScreen(s)
    }

    /**
     * Where a Vesper page goes back to when its parent is the title screen (or none): straight to a Vesper menu, so
     * the way back never passes through a TitleScreen another mod could swap.
     */
    fun menuFor(parent: Screen?): Screen? {
        val mc = Minecraft.getInstance()
        if (!active() || mc.level != null) return parent
        return if (parent == null || (parent is TitleScreen && Vesper.shouldReplace(parent))) VesperMenuScreen() else parent
    }

    /** Vanilla in-between screens (loading, connecting, saving, disconnected, dialogs), mods' subclasses included. */
    private fun flow(s: Screen) = s is GenericMessageScreen || s is ProgressScreen || s is LevelLoadingScreen ||
        s is ConnectScreen || s is DisconnectedScreen || s is ConfirmScreen || s is AlertScreen

    /** Not the game's own screen and not Vesper's. Runtime names are intermediary (net.minecraft.class_NNN). */
    private fun foreign(s: Screen): Boolean {
        val n = s.javaClass.name
        return !(n.startsWith("net.minecraft.") || n.startsWith("com.mojang.") || n.startsWith("dev.toprak.vesper."))
    }

    internal fun debugState() = "booting=$booting armedAgo=${tick - armTick} stopped=$stopped other=${other?.javaClass?.name}"
}
