package dev.toprak.vesper.dev

import dev.toprak.vesper.Vesper
import dev.toprak.vesper.VesperConfig
import dev.toprak.vesper.media.SystemMedia
import dev.toprak.vesper.net.NetworkCards
import dev.toprak.vesper.net.NetworkStatus
import dev.toprak.vesper.net.PingState
import dev.toprak.vesper.ui.VesperMenuScreen
import dev.toprak.vesper.ui.VesperPauseScreen
import net.minecraft.client.gui.screens.PauseScreen
import net.minecraft.client.gui.screens.TitleScreen
import net.minecraft.client.multiplayer.ClientLevel
import net.minecraft.world.Difficulty
import net.minecraft.world.level.GameType
import net.minecraft.world.level.LevelSettings
import net.minecraft.world.level.WorldDataConfiguration
import net.minecraft.world.level.gamerules.GameRules
import net.minecraft.world.level.levelgen.WorldOptions
import net.minecraft.world.level.levelgen.presets.WorldPresets
import net.fabricmc.fabric.api.client.event.lifecycle.v1.ClientTickEvents
import net.fabricmc.fabric.api.client.screen.v1.ScreenEvents
import net.minecraft.client.Minecraft
import androidx.compose.ui.geometry.Rect
import java.io.File
import java.lang.management.ManagementFactory

/**
 * Headless test driver, only active with -Dvesper.harness=<dir>. It walks the menu through fixed states and
 * hands off to an outside script through marker files (ready-<step> from here, shot-<step> back) so the script
 * can take real presented-frame screenshots and send real X11 input (xdotool). Also records boot and frame times.
 * With -Dvesper.harness.vanilla=true the vanilla title screen and Game Menu are kept (baseline run).
 * After the menu steps it creates a flat singleplayer world, opens the Game Menu, measures it, clicks Resume,
 * opens it again and leaves the world through its quit button (real clicks from the script).
 */
object Harness {
    private val dir: File? = System.getProperty("vesper.harness")?.let { File(it).apply { mkdirs() } }
    val enabled get() = dir != null
    val forceVanilla: Boolean = System.getProperty("vesper.harness.vanilla") == "true"
    private val slowmo: Float = System.getProperty("vesper.harness.slowmo")?.toFloatOrNull() ?: 4f
    /** -Dvesper.harness.suite=v5: after the pause steps, walk the 0.5 pages (mouse-look, classic, worlds, create, servers, settings). */
    val suite: String? = System.getProperty("vesper.harness.suite")

    @Volatile var animationScale: Float = 1f
        private set

    private val cards = HashMap<String, Rect>()
    private var step = "boot"
    private var stepAt = 0L
    private var firstScreenAt = 0L
    private var menuInitAt = 0L

    // frame timing
    private val intervals = ArrayList<Double>()
    private val renderCosts = ArrayList<Double>()
    private var lastFrame = 0L
    private var renderStart = 0L
    private var sampling = false

    private fun jvmMs() = System.currentTimeMillis() - ManagementFactory.getRuntimeMXBean().startTime

    fun init() {
        val d = dir ?: return
        Vesper.log.info("[harness] active, dir={}, slowmo={}, vanilla={}", d, slowmo, forceVanilla)
        ScreenEvents.AFTER_INIT.register { _, screen, _, _ ->
            ScreenEvents.beforeRender(screen).register { _, _, _, _, _ -> renderStart = System.nanoTime() }
            ScreenEvents.afterRender(screen).register { _, _, _, _, _ -> frame() }
        }
        ClientTickEvents.END_CLIENT_TICK.register { tick(it) }
    }

    fun menuInit(screen: VesperMenuScreen) { if (enabled) menuInitAt = System.nanoTime() }

    fun entranceStarted() {
        if (!enabled) return
        val ms = if (menuInitAt == 0L) -1 else (System.nanoTime() - menuInitAt) / 1_000_000
        Vesper.log.info("[harness] entrance started {} ms after menu init, {} ms after JVM start", ms, jvmMs())
    }

    fun cardBounds(id: String, r: Rect, density: Float) { if (enabled || Probe.on) { cards[id] = r; cardsAt[id] = System.nanoTime() } }
    private val cardsAt = HashMap<String, Long>()
    internal fun boundsAt(id: String): Long = cardsAt[id] ?: 0L
    /** A control left the composition (list row scrolled away, page switched): its bounds are no longer valid. */
    fun forget(id: String) { if (enabled || Probe.on) { cards.remove(id); cardsAt.remove(id) } }
    internal fun bounds(id: String): Rect? = cards[id]
    internal fun boundsIds(): List<String> = cards.keys.toList()
    /** Forget controls' bounds (a page switch disposes them; the next layout reports the new ones). */
    internal fun clearBounds(vararg prefixes: String) { cards.keys.removeIf { k -> prefixes.any { k.startsWith(it) } } }
    internal fun dir(): File? = dir

    // ---- v5 hooks (no-ops unless the harness runs)
    fun worldsLoaded(n: Int) { if (enabled) Vesper.log.info("[harness] worlds screen: {} worlds", n) }
    fun serversOpened(screen: Any) { if (enabled) Vesper.log.info("[harness] servers screen open: {}", screen::class.java.simpleName) }
    fun settingsOpened(screen: Any) { if (enabled) Vesper.log.info("[harness] settings hub open") }
    fun classicButton(x: Int, y: Int, screen: Any) { if (enabled || Probe.on) { classicButtonGui = x to y; Vesper.log.info("[harness] classic title: 'Vesper menu' button at gui {} {}", x, y) } }
    @Volatile internal var classicButtonGui: Pair<Int, Int>? = null

    /** Hero pose, written by PlayerHero every frame while the harness runs (mouse-look proof). */
    @Volatile var pose: FloatArray = FloatArray(4)
    private val trace = ArrayList<String>()
    @Volatile private var traceUntil = 0L
    private var traceT0 = 0L
    fun heroPose(headYaw: Float, headPitch: Float, bodyYaw: Float, headWorldYaw: Float) {
        if (!enabled && !Probe.on) return
        pose = floatArrayOf(headYaw, headPitch, bodyYaw, headWorldYaw)
        val now = System.nanoTime()
        if (now < traceUntil) synchronized(trace) { trace += String.format(java.util.Locale.ROOT, "%.1f %.2f %.2f %.2f %.2f", (now - traceT0) / 1e6, headYaw, headPitch, bodyYaw, headWorldYaw) }
    }
    internal fun startTrace(ms: Long) { synchronized(trace) { trace.clear() }; traceT0 = System.nanoTime(); traceUntil = traceT0 + ms * 1_000_000 }
    internal fun takeTrace(): List<String> = synchronized(trace) { trace.toList() }
    internal fun tracing() = System.nanoTime() < traceUntil

    private fun frame() {
        val now = System.nanoTime()
        if (sampling) {
            if (lastFrame != 0L) intervals += (now - lastFrame) / 1e6
            if (renderStart != 0L) renderCosts += (now - renderStart) / 1e6
        }
        lastFrame = now
    }

    private var seekLogged = false
    private var worldAt = 0L
    private var promptSince = 0L
    private fun xy(r: Rect) = "${r.center.x.toInt()} ${r.center.y.toInt()}"

    private fun write(name: String, text: String = "") = File(dir, name).writeText(text)
    private fun seen(name: String) = File(dir, name).exists()
    private fun go(next: String) { step = next; stepAt = System.currentTimeMillis() }
    private fun since() = System.currentTimeMillis() - stepAt

    private fun tick(mc: Minecraft) {
        when (step) {
            "boot" -> {
                if (mc.overlay != null || mc.screen == null) return
                if (firstScreenAt == 0L) {
                    firstScreenAt = System.currentTimeMillis()
                    val line = "menu visible ${jvmMs()} ms after JVM start; screen=${mc.screen!!::class.java.name}"
                    Vesper.log.info("[harness] {}", line)
                    write("boot.txt", line + "\n")
                }
                if (System.currentTimeMillis() - firstScreenAt < 4000) return
                write("screen.txt", mc.screen!!::class.java.name + "\n")
                if (mc.screen is VesperMenuScreen) {
                    animationScale = slowmo
                    Vesper.open(mc) // fresh menu: the entrance plays again, slowed down for the frame capture
                    write("ready-entrance", "$slowmo\n")
                    go("entrance")
                } else go("full-wait")
            }
            "entrance" -> if (seen("shot-entrance") || since() > 90_000) { animationScale = 1f; go("full-wait") }
            "full-wait" -> {
                val st = NetworkStatus.states[NetworkCards.NETWORK]
                if ((st != null && st !is PingState.Checking) || since() > 12_000 || mc.screen !is VesperMenuScreen) {
                    write("ready-full"); go("full")
                }
            }
            "full" -> if (seen("shot-full") || since() > 60_000) {
                intervals.clear(); renderCosts.clear(); lastFrame = 0L; sampling = true; go("frames")
            }
            "frames" -> if (intervals.size >= 240 || since() > 60_000) {
                sampling = false
                write("frames.txt", stats(mc))
                Vesper.log.info("[harness] frames: {}", stats(mc).replace('\n', ' '))
                if (mc.screen is VesperMenuScreen) {
                    // hover the primary action, then click the other segment of the play card (fresh test dir: no
                    // worlds, so the card opens on Multiplayer and the click shows Singleplayer)
                    val r = cards["primary"]; val seg = cards["seg-0"]
                    write("ready-hover", if (r != null && seg != null) "${xy(r)} ${xy(seg)}\n" else "-1 -1 -1 -1\n")
                    go("hover")
                } else go("world")
            }
            "hover" -> if (seen("shot-hover") || since() > 60_000) { write("ready-focus"); go("focus") }
            "focus" -> if (seen("shot-focus") || since() > 60_000) {
                // music widget: system media only (Minecraft's own music is never shown)
                go("music-system")
            }
            "music-system" -> if ((SystemMedia.track != null && since() > 3000) || since() > 15_000) {
                val r = cards["music-next"]
                Vesper.log.info("[harness] system media: {}", SystemMedia.track)
                write("ready-music-system", if (SystemMedia.track != null && r != null) "${r.center.x.toInt()} ${r.center.y.toInt()}\n" else "-1 -1\n")
                go("music-system-shot")
            }
            "music-system-shot" -> if (seen("shot-music-system") || since() > 60_000) {
                Vesper.log.info("[harness] system media after click: {}", SystemMedia.track)
                go("music-seek")
            }
            // seek bar: click at 25 %, then drag from 25 % to 75 % (real X11 input); the script shoots hover + after
            "music-seek" -> if (since() > 1500) {
                val r = cards["music-bar"]; val t = SystemMedia.track
                Vesper.log.info("[harness] seek bar: {} canSeek={} pos={} dur={}", r, t?.canSeek, t?.positionAt(), t?.durationMs)
                write("ready-music-seek", if (r != null && t?.canSeek == true) {
                    val y = r.center.y.toInt(); val x1 = (r.left + r.width * 0.25f).toInt(); val x2 = (r.left + r.width * 0.75f).toInt()
                    "$x1 $y $x2\n"
                } else "-1 -1 -1\n")
                go("music-seek-shot")
            }
            "music-seek-shot" -> if (seen("shot-music-seek-click")) {
                if (!seekLogged) { seekLogged = true; Vesper.log.info("[harness] after seek click: pos={} of {}", SystemMedia.track?.positionAt(), SystemMedia.track?.durationMs) }
                if (seen("shot-music-seek")) {
                    Vesper.log.info("[harness] after seek drag: pos={} of {}", SystemMedia.track?.positionAt(), SystemMedia.track?.durationMs)
                    go("world")
                }
            } else if (since() > 60_000) go("world")
            // ---- pause menu: a flat singleplayer world, made here without any UI
            "world" -> {
                runCatching {
                    val name = "vesper-pause-test"
                    val cfg = WorldDataConfiguration.DEFAULT
                    val settings = LevelSettings(name, GameType.SURVIVAL, false, Difficulty.PEACEFUL, true, GameRules(cfg.enabledFeatures()), cfg)
                    mc.createWorldOpenFlows().createFreshLevel(name, settings, WorldOptions(20261212L, false, false),
                        { WorldPresets.createFlatWorldDimensions(it) }, mc.screen ?: TitleScreen())
                    Vesper.log.info("[harness] creating flat world '{}'", name)
                    go("world-wait")
                }.onFailure { Vesper.log.error("[harness] couldn't create the test world", it); go("quit") }
            }
            "world-wait" -> {
                val inWorld = mc.level != null && mc.player != null && mc.screen == null && mc.overlay == null
                if (inWorld && worldAt == 0L) { worldAt = System.currentTimeMillis(); Vesper.log.info("[harness] in world after {} ms", since()) }
                if (!inWorld) worldAt = 0L
                // a first-join prompt from another mod (Polydium's "Try Vulkan" notice): dismiss it like Esc would
                val s = mc.screen
                if (mc.level != null && mc.player != null && s != null && s !is PauseScreen && !s::class.java.name.contains("LevelLoading")) {
                    if (promptSince == 0L) promptSince = System.currentTimeMillis()
                    else if (System.currentTimeMillis() - promptSince > 3000) {
                        Vesper.log.info("[harness] dismissing {} over the world", s::class.java.name)
                        s.onClose(); promptSince = 0L
                    }
                } else promptSince = 0L
                if (worldAt != 0L && System.currentTimeMillis() - worldAt > 10_000) { mc.pauseGame(false); go("pause-wait") }
                else if (since() > 240_000) { Vesper.log.error("[harness] world never became playable (screen={})", mc.screen); go("quit") }
            }
            "pause-wait" -> if (since() > 2500) {
                val name = mc.screen?.let { it::class.java.name } ?: "none"
                write("pause-screen.txt", name + "\n")
                Vesper.log.info("[harness] pause screen: {}", name)
                write("ready-pause"); go("pause-shot")
            }
            "pause-shot" -> if (seen("shot-pause") || since() > 60_000) {
                intervals.clear(); renderCosts.clear(); lastFrame = 0L; sampling = true; go("pause-frames")
            }
            "pause-frames" -> if (intervals.size >= 240 || since() > 60_000) {
                sampling = false
                write("pause-frames.txt", stats(mc))
                Vesper.log.info("[harness] pause frames: {}", stats(mc).replace('\n', ' '))
                val r = cards["pause-resume"]
                write("ready-pause-hover", if (mc.screen is VesperPauseScreen && r != null) "${xy(r)}\n" else "-1 -1\n")
                go("pause-hover")
            }
            "pause-hover" -> if (seen("shot-pause-hover") || since() > 60_000) go("pause-resumed")
            "pause-resumed" -> if (since() > 2000) {
                Vesper.log.info("[harness] after Resume click: screen={}, paused={}", mc.screen?.let { it::class.java.simpleName }, mc.isPaused)
                if (mc.screen == null) mc.pauseGame(false)
                go("pause-again")
            }
            "pause-again" -> if (since() > 2500) {
                val r = cards["pause-quit"]
                write("ready-pause-quit", if (mc.screen is VesperPauseScreen && r != null) "${xy(r)}\n" else "-1 -1\n")
                go("pause-left")
            }
            "pause-left" -> {
                val out = mc.level == null && (mc.screen is VesperMenuScreen || mc.screen is TitleScreen)
                if (out && since() > 1500) {
                    Vesper.log.info("[harness] left the world through the pause menu: screen={}", mc.screen?.let { it::class.java.simpleName })
                    go(if (suite == "v5") "v5" else "quit")
                } else if (since() > 60_000) {
                    Vesper.log.warn("[harness] still in the world after the quit step (screen={}); disconnecting", mc.screen?.let { it::class.java.simpleName })
                    if (mc.level != null) mc.disconnectFromWorld(ClientLevel.DEFAULT_QUIT_MESSAGE)
                    go("quit-wait")
                }
            }
            "quit-wait" -> if (mc.level == null && since() > 3000) go(if (suite == "v5") "v5" else "quit")
            "v5" -> if (V5.tick(mc)) go("quit")
            "quit" -> { write("done"); go("stopped"); mc.stop() }
        }
    }

    private fun stats(mc: Minecraft): String {
        fun pct(xs: List<Double>, p: Double) = if (xs.isEmpty()) Double.NaN else xs.sorted()[((xs.size - 1) * p).toInt()]
        val avg = intervals.average()
        return buildString {
            append("screen=${mc.screen?.let { it::class.java.simpleName }} window=${mc.window.width}x${mc.window.height} frames=${intervals.size}\n")
            append(String.format(java.util.Locale.ROOT, "interval_ms avg=%.2f p50=%.2f p95=%.2f max=%.2f fps=%.1f\n",
                avg, pct(intervals, 0.5), pct(intervals, 0.95), intervals.maxOrNull() ?: Double.NaN, 1000.0 / avg))
            append(String.format(java.util.Locale.ROOT, "screen_render_ms avg=%.3f p95=%.3f\n", renderCosts.average(), pct(renderCosts, 0.95)))
        }
    }
}