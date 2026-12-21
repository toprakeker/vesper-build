@file:OptIn(org.polyfrost.oneconfig.api.ui.v1.ExperimentalOneConfigUiApi::class)

package dev.toprak.vesper.dev

import dev.toprak.vesper.Vesper
import dev.toprak.vesper.VesperConfig
import dev.toprak.vesper.account.Account
import dev.toprak.vesper.account.Accounts
import dev.toprak.vesper.account.AccountsScreen
import dev.toprak.vesper.blur.MotionBlur
import dev.toprak.vesper.ui.HeroLook
import dev.toprak.vesper.ui.VesperMenuScreen
import dev.toprak.vesper.ui.VesperPauseScreen
import dev.toprak.vesper.ui.create.VesperCreateWorldScreen
import dev.toprak.vesper.ui.servers.VesperServersScreen
import dev.toprak.vesper.ui.settings.VesperSettingsScreen
import dev.toprak.vesper.ui.worlds.VesperWorldsScreen
import dev.toprak.vesper.vconfig.HudGeom
import dev.toprak.vesper.vconfig.Huds
import dev.toprak.vesper.vconfig.ModEntry
import dev.toprak.vesper.vconfig.Oc
import dev.toprak.vesper.vconfig.VcHarness
import dev.toprak.vesper.vconfig.VcHudScreen
import dev.toprak.vesper.vconfig.VcScreen
import net.fabricmc.fabric.api.client.event.lifecycle.v1.ClientTickEvents
import net.minecraft.client.Minecraft
import net.minecraft.client.OptionInstance
import net.minecraft.client.gui.screens.PauseScreen
import net.minecraft.client.gui.screens.TitleScreen
import net.minecraft.client.gui.screens.inventory.ContainerScreen
import net.minecraft.client.multiplayer.ClientLevel
import net.minecraft.client.multiplayer.ServerList
import net.minecraft.network.chat.Component
import net.minecraft.world.entity.player.Inventory
import net.minecraft.world.inventory.ChestMenu
import org.polyfrost.oneconfig.api.config.v1.ConfigManager
import org.polyfrost.oneconfig.api.config.v1.Property
import org.polyfrost.oneconfig.api.config.v1.Tree
import org.polyfrost.oneconfig.api.hud.v1.Hud
import org.polyfrost.oneconfig.api.ui.v1.keybind.OneConfigKeybind
import java.io.File
import java.util.Locale
import kotlin.math.abs

/**
 * The 0.5.1 headless UI suite (-Dvesper.suite=<dir>, tools/suite-remote.sh). It walks every Vesper screen with REAL
 * input: each `act` hands the outside script a command file (move/click/down/up/drag/wheel/key/type/shot/sleep) that
 * the script performs with xdotool on the game's X display, then the next step checks the game state (and what the
 * controls drew, through [Probe]). Results: `results.txt` (PASS/FAIL/INFO lines), `meta.txt` (rectangles for the
 * pixel checks the script runs on the screenshots afterwards).
 *
 * -Dvesper.suite.part=all|blur picks the walk (blur = only the in-world motion blur part, for the OpenGL run).
 */
internal object Suite {
    internal val dir: File? = System.getProperty("vesper.suite")?.let { File(it).apply { mkdirs() } }
    val enabled get() = dir != null
    internal val part = System.getProperty("vesper.suite.part") ?: "all"

    internal class Step(val name: String, val timeoutMs: Long, val until: (Minecraft) -> Boolean, val run: (Minecraft) -> Unit)
    internal val steps = ArrayDeque<Step>()
    private var cur: Step? = null
    internal var curAt = 0L
    internal var seq = 0
    private val results = ArrayList<String>()

    // ------------------------------------------------------------------------------------------------ DSL
    internal fun step(name: String, timeoutMs: Long = 30_000, until: (Minecraft) -> Boolean = { true }, run: (Minecraft) -> Unit) {
        steps += Step(name, timeoutMs, until, run)
    }
    internal fun waitMs(ms: Long) { val t = longArrayOf(0); step("wait", ms + 5000, { System.currentTimeMillis() - t[0] >= ms }) { t[0] = System.currentTimeMillis() } }
    internal fun waitFor(name: String, timeoutMs: Long = 20_000, cond: (Minecraft) -> Boolean) = step("wait-$name", timeoutMs, cond) {}
    /** Real input: [cmds] is computed when the step runs (bounds are known by then). */
    internal fun act(name: String, cmds: (Minecraft) -> List<String>) {
        val id = IntArray(1)
        val lastShot = arrayOfNulls<String>(1)
        step("act-$name", 180_000, { mc -> File(dir, "done-%03d-$name".format(id[0])).exists().also { done ->
            // alignment pass: the controls' layout bounds of a screenshot that ends the act (nothing moved after it)
            if (done) lastShot[0]?.let { shotRects(it); lastShot[0] = null } } }) { mc ->
            id[0] = ++seq
            val c = runCatching { cmds(mc) }.getOrElse { fail("act-$name", "commands threw ${it.javaClass.simpleName}: ${it.message}"); emptyList() }
            val si = c.indexOfLast { it.startsWith("shot ") }
            lastShot[0] = if (si >= 0 && c.drop(si + 1).none { l -> l.split(' ').first() in INPUT_OPS }) c[si].removePrefix("shot ").trim() else null
            File(dir, "act-%03d-$name".format(id[0])).writeText(c.joinToString("\n", postfix = "\n"))
        }
    }
    private val INPUT_OPS = setOf("move", "click", "rclick", "down", "up", "drag", "wheel", "key", "keydown", "keyup", "clear", "type")
    /** Screen init time: bounds reported before it belong to an earlier screen and are left out of the rects dump. */
    @Volatile internal var screenInitAt = 0L
    private fun shotRects(shot: String) {
        val t0 = screenInitAt
        val lines = Harness.boundsIds().mapNotNull { id ->
            val r = Harness.bounds(id) ?: return@mapNotNull null
            if (Harness.boundsAt(id) < t0) return@mapNotNull null
            "$shot ${id.replace(' ', '_')} ${r.left.toInt()} ${r.top.toInt()} ${r.width.toInt()} ${r.height.toInt()}"
        }
        if (lines.isNotEmpty()) File(dir, "rects.txt").appendText(lines.joinToString("\n", postfix = "\n"))
    }
    internal fun shot(name: String, settleMs: Long = 900) = act("shot-$name") { listOf("sleep ${settleMs / 1000.0}", "shot $name") }

    internal fun pass(name: String, detail: String = "") = record("PASS $name $detail")
    internal fun fail(name: String, detail: String = "") = record("FAIL $name $detail")
    internal fun info(name: String, detail: String) = record("INFO $name $detail")
    internal fun check(name: String, ok: Boolean, detail: String = "") = if (ok) pass(name, detail) else fail(name, detail)
    internal fun record(line: String) {
        results += line; Vesper.log.info("[suite] {}", line)
        File(dir, "results.txt").writeText(results.joinToString("\n") + "\n")
    }
    internal fun meta(line: String) = File(dir, "meta.txt").appendText(line + "\n")

    internal fun r(id: String) = Harness.bounds(id) ?: VcHarness.rect(id)
    /** Where the game window sits on the X screen (the QA tour resizes it; moves are in screen pixels). */
    @Volatile internal var originX = 0
    @Volatile internal var originY = 0
    internal fun xy(id: String): String? = r(id)?.let { "${it.center.x.toInt() + originX} ${it.center.y.toInt() + originY}" }
    internal fun click(id: String, after: Double = 0.9): List<String> =
        xy(id)?.let { listOf("move $it", "sleep 0.35", "click", "sleep $after") } ?: listOf("log missing $id")
    internal fun hover(id: String, after: Double = 0.8): List<String> = xy(id)?.let { listOf("move $it", "sleep $after") } ?: listOf("log missing $id")
    internal fun rectMeta(shotName: String, id: String) { r(id)?.let { meta("$shotName $id ${it.left.toInt()} ${it.top.toInt()} ${it.width.toInt()} ${it.height.toInt()}") } }
    internal fun scr(mc: Minecraft) = mc.screen?.javaClass?.simpleName ?: "none"
    internal fun f2(v: Float) = String.format(Locale.ROOT, "%.2f", v)

    fun init() {
        val d = dir ?: return
        Vesper.log.info("[suite] active, dir={}, part={}", d, part)
        net.fabricmc.fabric.api.client.screen.v1.ScreenEvents.AFTER_INIT.register { _, _, _, _ -> screenInitAt = System.nanoTime() }
        plan()
        ClientTickEvents.END_CLIENT_TICK.register { mc -> tick(mc); turnTick(mc) }
    }

    private fun tick(mc: Minecraft) {
        val s = cur
        if (s == null) {
            val next = steps.removeFirstOrNull() ?: return
            cur = next; curAt = System.currentTimeMillis()
            runCatching { mc.toastManager.clear() }
            if (part != "menuguard") dev.toprak.vesper.MenuGuard.input() // a harness step stands for the player
            runCatching { next.run(mc) }.onFailure { fail(next.name, "threw ${it.javaClass.simpleName}: ${it.message}"); Vesper.log.error("[suite] step {}", next.name, it) }
            return
        }
        val done = runCatching { s.until(mc) }.getOrDefault(true)
        if (done) cur = null
        else if (System.currentTimeMillis() - curAt > s.timeoutMs) { fail(s.name, "timeout (screen=${scr(mc)})"); cur = null }
    }

    // camera turning for the motion blur shots (degrees per tick, 0 = still)
    @Volatile private var turnPerTick = 0f
    private fun turnTick(mc: Minecraft) {
        val p = mc.player ?: return
        if (turnPerTick != 0f) { p.yRot = p.yRot + turnPerTick; p.yHeadRot = p.yRot }
    }

    // ------------------------------------------------------------------------------------------------ plan
    private fun plan() {
        if (part == "qa") { QaTour.plan(this); return }
        if (part == "menuguard") { MenuGuardTest.plan(this); return }
        step("boot", 600_000, { it.overlay == null && it.screen != null }) {}
        waitMs(6000)
        step("boot-check") { mc ->
            if (part != "pp") check("boot-vesper-menu", mc.screen is VesperMenuScreen, "screen=${scr(mc)}")
            VesperConfig.reducedMotion = false // the mouse-look is off under Reduce motion
        }
        if (part == "blur") { worldCreateHeadless(); blurPart(); leaveWorld(); quit(); return }
        if (part == "pp") {
            // Poly+ installed (its own lobby menu on): Vesper must step aside on the title screen and the pause menu,
            // and VesperConfig, the HUD editor and the motion blur must still work
            step("pp-title") { mc -> info("pp-title-screen", scr(mc)); check("pp-vesper-defers-title", mc.screen !is VesperMenuScreen, "screen=${mc.screen?.javaClass?.name}") }
            shot("pp-title", 500)
            worldCreateHeadless(); hudEditor(); vesperConfig(); blurPart()
            act("pp-pause") { listOf("key Escape", "sleep 3", "shot pp-pause") }
            step("pp-pause-check") { mc -> info("pp-pause-screen", "${mc.screen?.javaClass?.name}"); check("pp-pause-no-crash", mc.screen != null) }
            leaveWorld(); quit(); return
        }
        if (part != "world") { mainMenu(); settings(); accounts() }
        worldsCreateAndJoin()
        inWorld()
        worldsManage()
        servers()
        quit()
    }

    // ------------------------------------------------------------------------------------------------ main menu
    private fun mainMenu() {
        shot("menu")
        step("menu-meta") { rectMeta("menu", "play-card"); check("menu-play-card", r("play-card") != null) }
        for (n in listOf("Play", "Worlds", "Servers", "Mods", "Settings")) act("hover-nav-$n") { hover("nav-$n") + listOf("shot menu-hover-nav-$n") }
        for (n in listOf("Classic menu", "Quit game")) act("hover-icon-$n") { hover("icon-$n") + listOf("shot menu-hover-${n.replace(' ', '_')}") }
        act("hover-account") { hover("account-pill") + listOf("shot menu-hover-account") }
        act("hover-primary") { hover("primary") + listOf("shot menu-hover-primary") }
        act("seg-0") { click("seg-0", 1.0) + listOf("shot menu-seg-singleplayer") }
        act("seg-1") { click("seg-1", 1.0) + listOf("shot menu-seg-multiplayer") }
        step("seg-check") { mc -> check("menu-segments", mc.screen is VesperMenuScreen && r("primary") != null, "screen=${scr(mc)}") }
        // ---- mouse-look: 9 cursor positions around the model's real eye point, one straight above the head
        val pts = LinkedHashMap<String, Pair<Int, Int>>()
        step("look-plan") { mc ->
            val b = r("hero") ?: run { fail("look-hero-bounds", "no hero box"); return@step }
            val e = HeroLook.eye(b.left, b.top, b.width, b.height)
            val w = mc.window.width; val h = mc.window.height
            val dx = (w * 0.22f).toInt(); val ex = e[0].toInt(); val ey = e[1].toInt()
            val up = (ey - h * 0.28f).toInt().coerceAtLeast(4); val dn = (ey + h * 0.3f).toInt().coerceAtMost(h - 4)
            pts["above-head"] = ex to (ey - (b.height * 0.25f).toInt()).coerceAtLeast(4)
            pts["top-of-screen-above-head"] = ex to 6
            pts["up-left"] = (ex - dx).coerceAtLeast(4) to up; pts["up-right"] = (ex + dx).coerceAtMost(w - 4) to up
            pts["left"] = (ex - dx).coerceAtLeast(4) to ey; pts["right"] = (ex + dx).coerceAtMost(w - 4) to ey
            pts["down-left"] = (ex - dx).coerceAtLeast(4) to dn; pts["down-right"] = (ex + dx).coerceAtMost(w - 4) to dn
            pts["below"] = ex to dn
            info("look-eye", "eye px=${ex},${ey} hero=${b.left.toInt()},${b.top.toInt()} ${b.width.toInt()}x${b.height.toInt()}")
        }
        val poses = LinkedHashMap<String, FloatArray>()
        for (n in listOf("above-head", "top-of-screen-above-head", "up-left", "up-right", "left", "right", "down-left", "down-right", "below")) {
            act("look-$n") { val p = pts[n]; if (p == null) listOf("log no point") else listOf("move ${p.first} ${p.second}", "sleep 0.9") }
            step("look-$n-read") { poses[n] = Harness.pose.copyOf() }
            shot("look-$n", 50)
        }
        step("look-check") {
            fun p(n: String) = poses[n] ?: floatArrayOf(Float.NaN, Float.NaN, Float.NaN, Float.NaN)
            for ((n, v) in poses) info("look-pose-$n", "headWorldYaw=${f2(v[3])} headYawRel=${f2(v[0])} pitch=${f2(v[1])} body=${f2(v[2])}")
            val a = p("above-head"); val t = p("top-of-screen-above-head")
            check("look-above-head-faces-camera", abs(a[3]) < 1.5f, "world yaw ${f2(a[3])} (0 = facing the viewer)")
            check("look-above-head-looks-up", a[1] < -5f, "pitch ${f2(a[1])}")
            check("look-top-of-screen-faces-camera", abs(t[3]) < 1.5f && t[1] < -15f, "yaw ${f2(t[3])} pitch ${f2(t[1])}")
            check("look-below-faces-camera", abs(p("below")[3]) < 1.5f && p("below")[1] > 5f, "yaw ${f2(p("below")[3])} pitch ${f2(p("below")[1])}")
            for ((l, rr) in listOf("left" to "right", "up-left" to "up-right", "down-left" to "down-right")) {
                val L = p(l); val R = p(rr)
                check("look-symmetric-$l-$rr", abs(L[3] + R[3]) < 1.5f && L[3] > 10f && R[3] < -10f, "yaw ${f2(L[3])} / ${f2(R[3])}")
            }
            check("look-up-row-looks-up", p("up-left")[1] < -5f && p("up-right")[1] < -5f)
            check("look-down-row-looks-down", p("down-left")[1] > 5f && p("down-right")[1] > 5f)
        }
        // drag-to-spin then it settles back to rest
        act("hero-spin") { xy("hero")?.let { c -> val (x, y) = c.split(' ').map(String::toInt); listOf("drag $x $y ${x + 220} $y 12", "sleep 0.2", "shot hero-spin", "sleep 3") } ?: listOf() }
        step("hero-spin-check") { val p = Harness.pose; check("hero-spin-settles", abs(p[2] - HeroLook.REST_YAW) < 25f, "body ${f2(p[2])}") }
        // classic title screen and back
        act("classic") { click("icon-Classic menu", 2.5) }
        waitFor("classic-title") { it.screen is TitleScreen && Harness.classicButtonGui != null }
        step("classic-check") { mc -> check("classic-menu-opens-title", mc.screen is TitleScreen, "screen=${scr(mc)}") }
        act("classic-back") { mc -> val (gx, gy) = Harness.classicButtonGui!!; val s = mc.window.guiScale
            listOf("shot classic-title", "move ${(gx * s + 6).toInt()} ${(gy * s + 6).toInt()}", "sleep 0.5", "shot classic-hover", "click", "sleep 3") }
        step("classic-back-check") { mc -> check("classic-back-button", mc.screen is VesperMenuScreen, "screen=${scr(mc)}"); VesperConfig.mainMenu = true }
        // the main-menu nav really navigates
        act("nav-worlds") { click("nav-Worlds", 2.0) }
        step("nav-worlds-check") { mc -> check("nav-worlds", mc.screen is VesperWorldsScreen, "screen=${scr(mc)}") }
        act("nav-back") { click("page-back", 2.0) }
        step("nav-back-check") { mc -> check("page-back-to-menu", mc.screen is VesperMenuScreen, "screen=${scr(mc)}") }
        act("nav-servers") { click("nav-Servers", 2.0) }
        step("nav-servers-check") { mc -> check("nav-servers", mc.screen is VesperServersScreen, "screen=${scr(mc)}") }
        act("nav-servers-back") { click("page-back", 2.0) }
        act("nav-settings") { click("nav-Settings", 2.0) }
        step("nav-settings-check") { mc -> check("nav-settings", mc.screen is VesperSettingsScreen, "screen=${scr(mc)}") }
    }

    // ------------------------------------------------------------------------------------------------ settings
    internal fun options(mc: Minecraft): Map<String, OptionInstance<*>> {
        val out = LinkedHashMap<String, OptionInstance<*>>()
        var c: Class<*>? = mc.options.javaClass
        while (c != null) {
            for (f in c.declaredFields) if (OptionInstance::class.java.isAssignableFrom(f.type)) runCatching {
                f.isAccessible = true; val o = f.get(mc.options) as OptionInstance<*>; out.putIfAbsent(o.caption.string, o)
            }
            c = c.superclass
        }
        runCatching { for (s in net.minecraft.sounds.SoundSource.entries) mc.options.getSoundSourceOptionInstance(s).let { out.putIfAbsent(it.caption.string, it) } }
        return out
    }

    private val settingsSections = listOf("video", "audio", "controls", "chat", "skin", "accessibility", "language", "packs", "online", "motion", "vesper", "other")
    private val tested = HashSet<String>()
    private var sectionAt = 0L

    private fun settings() {
        step("settings-open") { mc -> if (mc.screen !is VesperSettingsScreen) mc.setScreen(dev.toprak.vesper.ScreenSwaps.settings(mc.screen)) }
        waitMs(2000)
        shot("settings")
        // static backdrop from here on: screenshots and the halo pixel checks compare like with like
        step("reduce-motion-on") { VesperConfig.reducedMotion = true }
        step("settings-meta") { rectMeta("settings-halo-on", "settings-sidebar"); rectMeta("settings-halo-on", "settings-content"); rectMeta("settings-halo-on", "page-toolbar") }
        // halo: the same backdrop with the panels hidden
        shot("settings-halo-on", 600)
        step("halo-hide") { Probe.hidePanels = true }
        shot("settings-halo-off", 700)
        step("halo-show") { Probe.hidePanels = false }
        for (sec in settingsSections) {
            // only rows laid out after the section switch count (rows of the previous section are disposed and never
            // report again, but their last bounds stay in the map)
            step("settings-$sec-mark") { sectionAt = System.nanoTime() }
            act("settings-$sec") { click("settings-$sec", 1.0) + listOf("shot settings-$sec") }
            controlsPass(sec, 0)
            // rows below the fold: scroll the list with the wheel, then test what came into view
            act("settings-$sec-scroll") { mc -> r("settings-content")?.let { c -> listOf("move ${c.center.x.toInt()} ${(c.top + c.height * 0.6f).toInt()}", "sleep 0.2", "wheel down 8", "sleep 1.4", "shot settings-$sec-scrolled") } ?: listOf() }
            controlsPass(sec, 1)
            act("settings-$sec-scroll2") { mc -> r("settings-content")?.let { c -> listOf("move ${c.center.x.toInt()} ${(c.top + c.height * 0.6f).toInt()}", "sleep 0.2", "wheel down 12", "sleep 1.4") } ?: listOf() }
            controlsPass(sec, 2)
            act("settings-$sec-top") { mc -> r("settings-content")?.let { c -> listOf("move ${c.center.x.toInt()} ${(c.top + c.height * 0.6f).toInt()}", "wheel up 40", "sleep 0.4") } ?: listOf() }
        }
        step("settings-coverage") { mc -> info("settings-controls-tested", "${tested.size}: ${tested.sorted().joinToString()}") }
        // a vanilla sub-screen opened from the hub comes back to the hub
        act("settings-controls-again") { click("settings-controls", 1.0) }
        act("settings-keybinds") { click("link-Key binds and mouse", 2.5) + listOf("shot settings-keybinds-screen") }
        step("settings-keybinds-check") { mc -> check("settings-subscreen-opens", mc.screen !is VesperSettingsScreen, "screen=${scr(mc)}") }
        act("settings-keybinds-esc") { listOf("key Escape", "sleep 2.0") }
        step("settings-keybinds-back") { mc -> check("settings-subscreen-returns", mc.screen is VesperSettingsScreen, "screen=${scr(mc)}") }
        act("settings-search") { click("settings-search", 0.4) + listOf("type fov", "sleep 1.0", "shot settings-search") }
        step("settings-search-check") { mc -> check("settings-search-finds", r("slider-FOV") != null || Harness.bounds("opt-FOV") != null, "") }
        act("settings-search-clear") { listOf("clear", "key BackSpace", "sleep 0.5") }
        act("settings-back") { click("page-back", 2.0) }
        step("settings-back-check") { mc -> check("settings-back-to-menu", mc.screen is VesperMenuScreen, "screen=${scr(mc)}") }
    }

    /** Every slider / switch / choice whose row is on screen now (pass [n] of a section): real drag, keys, wheel, clicks. */
    private fun controlsPass(sec: String, n: Int) {
        val todo = ArrayList<String>()
        step("settings-$sec-$n-collect") { mc ->
            todo.clear()
            val c = r("settings-content") ?: return@step
            val ids = Harness.boundsIds().filter { it.startsWith("slider-") || it.startsWith("toggle-") || (it.startsWith("choice-") && !Regex("-\\d+$").containsMatchIn(it)) } +
                Harness.boundsIds().filter { it.startsWith("choice-") && it.endsWith("-0") }.map { it.removeSuffix("-0") }.filter { Harness.bounds(it) == null }
            for (id in ids.distinct()) {
                val b = r(id) ?: r("$id-0") ?: continue
                if (b.top < c.top + 8 || b.bottom > c.bottom - 8 || b.width < 4) continue
                if (!tested.add("$sec/$id")) continue
                todo += id
            }
            // queue one sub-plan per control at the front
            val extra = ArrayList<Step>()
            for (id in todo) extra += controlSteps(sec, id)
            for (s in extra.asReversed()) steps.addFirst(s)
        }
    }

    private fun controlSteps(sec: String, id: String): List<Step> {
        val out = ArrayList<Step>()
        fun st(name: String, timeout: Long = 30_000, until: (Minecraft) -> Boolean = { true }, run: (Minecraft) -> Unit) { out += Step(name, timeout, until, run) }
        fun ac(name: String, cmds: (Minecraft) -> List<String>) {
            val idn = IntArray(1)
            st("act-$name", 120_000, { File(dir, "done-%03d-$name".format(idn[0])).exists() }) { mc ->
                idn[0] = ++seq
                File(dir, "act-%03d-$name".format(idn[0])).writeText(runCatching { cmds(mc) }.getOrDefault(emptyList()).joinToString("\n", postfix = "\n"))
            }
        }
        val caption = id.substringAfter('-')
        val safe = id.replace(Regex("[^A-Za-z0-9_.-]"), "_")
        var before: Any? = null
        fun value(mc: Minecraft): Any? = options(mc)[caption]?.get() ?: when (caption) {
            "Strength" -> VesperConfig.motionBlurStrength
            "Mode" -> VesperConfig.motionBlurMode
            "When" -> VesperConfig.motionBlurWhen
            else -> flagValue(caption)
        }
        when {
            id.startsWith("slider-") -> {
                if (caption == "Preset") {
                    // the preset applies a bundle of other options; whether it then reads back as that preset depends on
                    // the renderer mods installed, so this one is recorded (with what the game says), not judged
                    st("$safe-before") { mc -> before = mc.options.graphicsPreset().get() }
                    ac("$safe-drag") { _ -> r(id)?.let { b -> val y = b.center.y.toInt(); listOf("drag ${(b.left + b.width * 0.9f).toInt()} $y ${(b.left + b.width * 0.35f).toInt()} $y 14", "sleep 0.8", "shot settings-preset-after-drag") } ?: listOf() }
                    st("$safe-info") { mc -> info("settings-$sec-preset", "${before} -> ${mc.options.graphicsPreset().get()}"); runCatching { mc.options.graphicsPreset().set(before as net.minecraft.client.GraphicsPreset) } }
                    return out
                }
                if (caption == "GUI Scale") {
                    // keyboard only (a drag would rescale the page under the pointer); put it back to 3 after
                    st("$safe-before") { mc -> before = mc.options.guiScale().get() }
                    // focus it by clicking right on its thumb (a press elsewhere would jump the value there)
                    ac("$safe-focus") { mc -> r(id)?.let { b ->
                        @Suppress("UNCHECKED_CAST") val sv = mc.options.guiScale().values() as OptionInstance.SliderableValueSet<Int>
                        val f = sv.toSliderValue(mc.options.guiScale().get()).toFloat()
                        val k = 16f * mc.window.guiScale.toFloat().coerceAtLeast(1f) / 3f
                        val x = (b.left + k / 2 + (b.width - k) * f).toInt()
                        // at the top of its range (GUI 2 is the largest at 854x480) step down instead
                        listOf("move $x ${b.center.y.toInt()}", "click", "sleep 0.5", if (f > 0.99f) "key Left" else "key Right", "sleep 1.5") } ?: listOf() }
                    st("$safe-check") { mc -> check("settings-$sec-gui-scale-keyboard", mc.options.guiScale().get() != before, "${before} -> ${mc.options.guiScale().get()}")
                        mc.options.guiScale().set(before as Int); mc.resizeDisplay() }
                    return out
                }
                st("$safe-before") { mc -> before = value(mc) }
                // a real drag across the track: from 15% to 85% (or back when the value is already high)
                ac("$safe-drag") { mc ->
                    val b = r(id) ?: return@ac listOf()
                    val y = b.center.y.toInt(); val x1 = (b.left + b.width * 0.15f).toInt(); val x2 = (b.left + b.width * 0.85f).toInt()
                    val high = (before as? Number)?.toDouble()?.let { v -> runCatching { (options(mc)[caption]?.values() as? OptionInstance.SliderableValueSet<Any>)?.toSliderValue(v as Any) }.getOrNull() ?: 0.0 } ?: 0.0
                    if (high > 0.6) listOf("drag $x2 $y $x1 $y 14", "sleep 0.6") else listOf("drag $x1 $y $x2 $y 14", "sleep 0.6")
                }
                st("$safe-drag-check") { mc -> val v = value(mc); check("settings-$sec-slider-drag[$caption]", v != before, "$before -> $v") ; before = v }
                ac("$safe-keys") { listOf("key Left", "sleep 0.15", "key Left", "sleep 0.15", "key Left", "sleep 0.6") }
                st("$safe-keys-check") { mc -> val v = value(mc); check("settings-$sec-slider-keys[$caption]", v != before, "$before -> $v"); before = v }
                ac("$safe-wheel") { mc -> r(id)?.let { b -> listOf("move ${b.center.x.toInt()} ${b.center.y.toInt()}", "sleep 0.2", "wheel up 2", "sleep 0.6") } ?: listOf() }
                st("$safe-wheel-check") { mc -> val v = value(mc); check("settings-$sec-slider-wheel[$caption]", v != before, "$before -> $v") }
            }
            id.startsWith("toggle-") -> {
                st("$safe-before") { mc -> before = value(mc) }
                ac("$safe-click") { click(id, 0.45) }
                st("$safe-check") { mc ->
                    val v = value(mc); val vis = Probe.visualOf(id)
                    if (caption == "Fullscreen" && v == before && vis == v) info("settings-$sec-toggle[$caption]", "the game kept $v (no fullscreen mode on the virtual X display); drawn $vis matches")
                    else check("settings-$sec-toggle[$caption]", v != before && vis == v, "model $before -> $v, drawn $vis")
                }
                out += Step("$safe-reload-wait", 60_000, { it.overlay == null }) {}
                ac("$safe-click2") { click(id, 0.45) }
                st("$safe-check2") { mc -> val v = value(mc); check("settings-$sec-toggle-back[$caption]", v == before && Probe.visualOf(id) == v, "model $v, drawn ${Probe.visualOf(id)}") }
            }
            id.startsWith("choice-") -> {
                st("$safe-before") { mc -> before = value(mc) }
                // segments have their own ids (choice-X-0, -1...); a stepper has arrows: click its right half.
                // First segment; if that was already the value, the last one
                ac("$safe-click") { mc ->
                    val segs = (0..7).map { "$id-$it" }.filter { r(it) != null }
                    if (segs.size >= 2) click(segs.first(), 0.7) else r(id)?.let { b -> listOf("move ${(b.right - 10).toInt()} ${b.center.y.toInt()}", "click", "sleep 0.7") } ?: listOf()
                }
                ac("$safe-click-b") { mc ->
                    val segs = (0..7).map { "$id-$it" }.filter { r(it) != null }
                    if (value(mc) == before && segs.size >= 2) click(segs.last(), 0.7) else listOf()
                }
                st("$safe-check") { mc -> val v = value(mc); check("settings-$sec-choice[$caption]", v != before, "$before -> $v") }
                st("$safe-restore") { mc -> restoreOption(mc, caption, before) }
            }
        }
        return out
    }

    @Suppress("UNCHECKED_CAST")
    private fun restoreOption(mc: Minecraft, caption: String, v: Any?) {
        val o = options(mc)[caption] as? OptionInstance<Any> ?: return
        if (v != null) runCatching { o.set(v) }
    }

    private fun flagValue(title: String): Any? = when (title) {
        "Motion blur" -> VesperConfig.motionBlur
        "Keep the hand sharp" -> VesperConfig.motionBlurSharpHand
        "Blur behind menus" -> VesperConfig.motionBlurInMenus
        "Vesper main menu" -> VesperConfig.mainMenu
        "Vesper pause menu" -> VesperConfig.pauseMenu
        "Vesper worlds screen" -> VesperConfig.worldsScreen
        "Vesper create world" -> VesperConfig.createWorldScreen
        "Vesper servers screen" -> VesperConfig.serversScreen
        "Vesper settings" -> VesperConfig.settingsScreen
        "Step aside for Poly+" -> VesperConfig.deferToPolyPlus
        "Player on the menu" -> VesperConfig.playerModel
        "Music widget" -> VesperConfig.musicWidget
        "Live server status" -> VesperConfig.livePing
        "Panorama parallax" -> VesperConfig.parallax
        "Blur the background" -> VesperConfig.backgroundBlur
        "Reduce motion" -> VesperConfig.reducedMotion
        else -> runCatching { net.minecraft.world.entity.player.PlayerModelPart.entries.firstOrNull { it.getName().string == title }?.let { Minecraft.getInstance().options.isModelPartEnabled(it) } }.getOrNull()
    }

    // ------------------------------------------------------------------------------------------------ accounts
    private fun accounts() {
        step("accounts-open") { mc -> Accounts.refresh(); AccountsScreen.open(mc.screen) }
        waitFor("accounts", 20_000) { Accounts.state is Accounts.Loaded && it.screen is AccountsScreen }
        step("accounts-check") { mc ->
            val st = Accounts.state as? Accounts.Loaded
            val modrinth = st?.accounts?.filter { it.source == Account.Source.MODRINTH }.orEmpty()
            check("accounts-screen-opens", mc.screen is AccountsScreen, "screen=${scr(mc)}")
            check("accounts-fixture-read", modrinth.size >= 2, "modrinth rows=${modrinth.size} ${modrinth.map { it.name }}")
            check("accounts-expired-flag", modrinth.any { it.expired } && modrinth.any { !it.expired })
        }
        shot("accounts", 1500)
        step("accounts-switch") { mc ->
            dev.toprak.vesper.account.SessionSwitcher.init(mc)
            val launch = mc.user.name
            val a = dev.toprak.vesper.account.SessionSwitcher.offline("VesperAlpha")
            val r1 = dev.toprak.vesper.account.SessionSwitcher.switchTo(mc, a)
            check("accounts-switch", r1.ok && mc.user.name == "VesperAlpha", "user=${mc.user.name}")
            val back = dev.toprak.vesper.account.SessionSwitcher.switchTo(mc, Account(dev.toprak.vesper.account.SessionSwitcher.launchUser!!.profileId, launch, Account.Source.LAUNCH, null, 0))
            check("accounts-switch-back", back.ok && mc.user.name == launch, "user=${mc.user.name}")
        }
        act("accounts-esc") { listOf("key Escape", "sleep 1.5") }
        step("accounts-esc-check") { mc -> check("accounts-closes", mc.screen !is AccountsScreen, "screen=${scr(mc)}"); if (mc.screen !is VesperMenuScreen) Vesper.open(mc) }
        waitMs(1500)
    }

    // ------------------------------------------------------------------------------------------------ worlds
    private fun worldsCreateAndJoin() {
        step("worlds-open") { mc -> mc.setScreen(dev.toprak.vesper.ScreenSwaps.worlds(mc.screen)) }
        waitMs(2500)
        shot("worlds-empty")
        act("worlds-create") { click("worlds-create", 2.5) }
        waitFor("create-screen", 60_000) { it.screen is VesperCreateWorldScreen }
        waitMs(1500)
        act("create-name") { click("create-name", 0.3) + listOf("clear", "type Vesper Suite", "sleep 0.5", "shot create-game") }
        act("create-tab-1") { click("create-tab-1", 0.8) + listOf("shot create-world") }
        act("create-tab-2") { click("create-tab-2", 0.8) + listOf("shot create-more") }
        act("create-tab-0") { click("create-tab-0", 0.8) }
        // survival + peaceful: hearts show on the HUD, nothing attacks the test player
        act("create-mode") { click("create-mode-0", 0.5) + click("create-difficulty-0", 0.5) + listOf("shot create-set") }
        act("create-go") { click("create-go", 3.0) }
        joinWait("create")
        step("create-check") { mc -> check("worlds-create-and-join", mc.level != null && mc.player != null, "level=${mc.level != null}") ; info("world-folder", mc.singleplayerServer?.worldData?.levelName ?: "?") }
    }

    internal fun worldCreateHeadless() {
        step("world") { mc ->
            val name = "vesper-suite-blur"
            val cfg = net.minecraft.world.level.WorldDataConfiguration.DEFAULT
            val settings = net.minecraft.world.level.LevelSettings(name, net.minecraft.world.level.GameType.SURVIVAL, false, net.minecraft.world.Difficulty.PEACEFUL, true,
                net.minecraft.world.level.gamerules.GameRules(cfg.enabledFeatures()), cfg)
            mc.createWorldOpenFlows().createFreshLevel(name, settings, net.minecraft.world.level.levelgen.WorldOptions(20261213L, false, false),
                { net.minecraft.world.level.levelgen.presets.WorldPresets.createNormalWorldDimensions(it) }, mc.screen ?: TitleScreen())
        }
        joinWait("headless")
    }

    internal fun joinWait(tag: String) {
        var inAt = 0L
        step("join-$tag", 300_000, { mc ->
            val s = mc.screen
            if (mc.level != null && mc.player != null && s != null && !s.javaClass.name.contains("LevelLoading") && s !is PauseScreen) {
                // a first-join notice from another mod (Polydium's "Try Vulkan"): dismiss like Esc
                if (System.currentTimeMillis() - curAt > 12_000) { Vesper.log.info("[suite] dismissing {}", s.javaClass.name); s.onClose() }
            }
            val ok = mc.level != null && mc.player != null && mc.screen == null
            if (ok && inAt == 0L) inAt = System.currentTimeMillis()
            if (!ok) inAt = 0L
            ok && System.currentTimeMillis() - inAt > 8000
        }) {}
    }

    private fun worldsManage() {
        step("worlds-open-2") { mc -> mc.setScreen(dev.toprak.vesper.ScreenSwaps.worlds(VesperMenuScreen())) }
        waitMs(3000)
        var id = ""
        step("worlds-find") { _ -> id = Harness.boundsIds().firstOrNull { it.startsWith("world-") && it.contains("Vesper") && it != "world-play" } ?: ""; check("worlds-list-shows-new-world", id.isNotEmpty(), id) }
        act("worlds-select") { click(id, 0.8) + listOf("shot worlds-selected") }
        act("worlds-edit") { click("world-edit", 2.5) + listOf("shot worlds-edit-screen") }
        step("worlds-edit-check") { mc -> check("worlds-edit-opens", mc.screen is net.minecraft.client.gui.screens.worldselection.EditWorldScreen, "screen=${scr(mc)}") }
        act("worlds-edit-esc") { listOf("key Escape", "sleep 2.5") }
        step("worlds-edit-back") { mc -> check("worlds-edit-returns", mc.screen is VesperWorldsScreen, "screen=${scr(mc)}") }
        val backups = File(Minecraft.getInstance().gameDirectory, "backups")
        var nBefore = 0
        step("worlds-backup-before") { nBefore = backups.listFiles()?.size ?: 0 }
        act("worlds-select2") { click(id, 0.6) }
        act("worlds-backup") { click("world-backup", 4.0) }
        waitFor("backup-file", 30_000) { (backups.listFiles()?.size ?: 0) > nBefore }
        step("worlds-backup-check") { check("worlds-backup-creates-zip", (backups.listFiles()?.size ?: 0) > nBefore, "backups=${backups.listFiles()?.map { it.name }}") }
        act("worlds-delete") { click(id, 0.6) + click("world-delete", 1.0) + listOf("shot worlds-delete-dialog") }
        step("worlds-dialog-meta") { rectMeta("worlds-delete-dialog", "dialog-card") }
        act("worlds-delete-confirm") { click("dialog-confirm", 3.0) + listOf("shot worlds-after-delete") }
        step("worlds-delete-check") { mc ->
            val left = runCatching { mc.levelSource.findLevelCandidates().map { it.directoryName() } }.getOrDefault(emptyList())
            check("worlds-delete-removes", left.none { "world-$it" == id }, "left=$left")
        }
        act("worlds-back") { click("page-back", 2.0) }
    }

    // ------------------------------------------------------------------------------------------------ servers
    private fun servers() {
        val host = "lobby.minecraft.toprakeker.com"
        fun list(mc: Minecraft) = ServerList(mc).apply { load() }.let { l -> (0 until l.size()).map { l.get(it) } }
        step("servers-open") { mc -> mc.setScreen(dev.toprak.vesper.ScreenSwaps.servers(VesperMenuScreen())) }
        waitMs(3000)
        shot("servers")
        act("servers-add") { click("servers-add", 1.2) + listOf("shot servers-add-dialog") }
        step("servers-add-meta") { rectMeta("servers-add-dialog", "dialog-card") }
        act("servers-add-fill") { click("dialog-name", 0.3) + listOf("clear", "type Suite Lobby") + click("dialog-address", 0.3) + listOf("clear", "type $host", "sleep 0.5", "shot servers-add-filled") + click("dialog-confirm", 1.5) }
        step("servers-add-check") { mc -> val l = list(mc); check("servers-add-saves", l.any { it.name == "Suite Lobby" && it.ip == host }, l.joinToString { "${it.name}=${it.ip}" }) }
        act("servers-add2") { click("servers-add", 1.2) + click("dialog-name", 0.3) + listOf("clear", "type Suite Local") + click("dialog-address", 0.3) + listOf("clear", "type 127.0.0.1:25599", "sleep 0.4") + click("dialog-confirm", 1.5) }
        step("servers-add2-check") { mc -> check("servers-add-second", list(mc).any { it.ip == "127.0.0.1:25599" }) }
        act("servers-select") { click("server-$host", 1.0) + listOf("shot servers-selected") }
        act("servers-edit") { click("server-edit", 1.2) + click("dialog-name", 0.3) + listOf("clear", "type Suite Lobby Edited", "sleep 0.4") + click("dialog-confirm", 1.5) }
        step("servers-edit-check") { mc -> check("servers-edit-saves", list(mc).any { it.name == "Suite Lobby Edited" && it.ip == host }, list(mc).joinToString { it.name }) }
        var order = listOf<String>()
        step("servers-order-before") { mc -> order = list(mc).map { it.ip } }
        act("servers-select-local") { click("server-127.0.0.1:25599", 0.8) }
        act("servers-up") { (if (r("btn-Up") != null) click("btn-Up", 1.2) else click("icon-Move up", 1.2)) }
        step("servers-up-check") { mc -> val now = list(mc).map { it.ip }
            check("servers-reorder-up", now.indexOf("127.0.0.1:25599") == order.indexOf("127.0.0.1:25599") - 1, "$order -> $now"); order = now }
        act("servers-down") { (if (r("btn-Down") != null) click("btn-Down", 1.2) else click("icon-Move down", 1.2)) }
        step("servers-down-check") { mc -> val now = list(mc).map { it.ip }
            check("servers-reorder-down", now.indexOf("127.0.0.1:25599") == order.indexOf("127.0.0.1:25599") + 1, "$order -> $now") }
        act("servers-refresh") { click("servers-refresh", 9.0) + listOf("shot servers-refreshed") }
        step("servers-refresh-check") { mc -> check("servers-refresh", mc.screen is VesperServersScreen, "screen=${scr(mc)}") }
        act("servers-direct") { click("servers-direct", 1.2) + click("dialog-address", 0.3) + listOf("clear", "type $host", "sleep 0.5", "shot servers-direct-dialog", "key Escape", "sleep 1.0") }
        step("servers-direct-check") { mc -> check("servers-direct-dialog-cancels", mc.screen is VesperServersScreen && mc.level == null, "screen=${scr(mc)}") }
        for (ip in listOf(host, "127.0.0.1:25599")) {
            act("servers-delete-$ip") { click("server-$ip", 0.8) + click("server-delete", 1.0) + listOf("shot servers-delete-dialog-${ip.replace(':', '_')}") }
            // the confirm dialog's buttons only have bounds once it is open: its own step
            act("servers-delete-confirm-$ip") { click("dialog-confirm", 1.5) }
        }
        step("servers-delete-check") { mc -> val l = list(mc); check("servers-delete-removes", l.none { it.name.startsWith("Suite") }, l.joinToString { it.name }) }
        shot("servers-after", 800)
        act("servers-back") { click("page-back", 2.0) }
    }

    // ------------------------------------------------------------------------------------------------ in world
    private fun inWorld() {
        shot("world-hud", 500)
        hudEditor()
        vesperConfig()
        blurPart()
        pauseMenu()
    }

    private fun pauseMenu() {
        act("pause-open") { listOf("key Escape", "sleep 2.5") }
        step("pause-check") { mc -> check("pause-vesper", mc.screen is VesperPauseScreen, "screen=${scr(mc)}"); rectMeta("pause-halo-on", "pause-panel") }
        shot("pause-halo-on", 600)
        step("pause-hide") { Probe.hidePanels = true }
        shot("pause-halo-off", 800)
        step("pause-show") { Probe.hidePanels = false }
        act("pause-hover") { hover("pause-resume") + listOf("shot pause-hover") }
        act("pause-options") { click("pause-tile-Options", 2.0) + listOf("shot pause-options") }
        step("pause-options-check") { mc -> check("pause-options-opens-settings", mc.screen is VesperSettingsScreen, "screen=${scr(mc)}") }
        act("pause-options-back") { click("page-back", 2.0) }
        step("pause-options-back-check") { mc -> check("pause-options-back", mc.screen is VesperPauseScreen, "screen=${scr(mc)}") }
        act("pause-accounts") { click("pause-tile-Accounts", 2.0) + listOf("shot pause-accounts") }
        step("pause-accounts-check") { mc -> check("pause-accounts-opens", mc.screen is AccountsScreen, "screen=${scr(mc)}") }
        act("pause-accounts-esc") { listOf("key Escape", "sleep 2.0") }
        step("pause-reopen") { mc -> if (mc.screen !is VesperPauseScreen) mc.setScreen(VesperPauseScreen()) }
        waitMs(1500)
        act("pause-classic") { click("pause-classic", 2.0) + listOf("shot pause-classic") }
        step("pause-classic-check") { mc -> check("pause-classic-opens-vanilla", mc.screen is PauseScreen, "screen=${scr(mc)}") }
        act("pause-classic-esc") { listOf("key Escape", "sleep 1.5", "key Escape", "sleep 2.5") }
        step("pause-again") { mc -> if (mc.screen !is VesperPauseScreen) mc.setScreen(VesperPauseScreen()) }
        waitMs(1500)
        act("pause-resume") { click("pause-resume", 2.0) }
        step("pause-resume-check") { mc -> check("pause-resume-closes", mc.screen == null && !mc.isPaused, "screen=${scr(mc)} paused=${mc.isPaused}") }
        act("pause-quit-open") { listOf("key Escape", "sleep 2.5") }
        act("pause-quit") { click("pause-quit", 6.0) }
        waitFor("pause-left", 60_000) { it.level == null && it.screen != null }
        step("pause-quit-check") { mc -> check("pause-save-and-quit", mc.level == null, "screen=${scr(mc)}") }
        waitMs(2000)
    }

    internal fun leaveWorld() {
        step("leave") { mc -> mc.disconnectFromWorld(ClientLevel.DEFAULT_QUIT_MESSAGE) }
        waitMs(4000)
    }

    internal fun quit() {
        step("quit") { mc -> File(dir, "done").writeText(results.joinToString("\n") + "\n"); mc.stop() }
    }

    // ------------------------------------------------------------------------------------------------ motion blur
    private fun blurPart() {
        step("blur-setup") { mc ->
            mc.options.hideGui = false
            VesperConfig.motionBlur = true; VesperConfig.motionBlurStrength = 50f; VesperConfig.motionBlurMode = 0; VesperConfig.motionBlurWhen = 0
            info("blur-polyblur-loaded", "${net.fabricmc.loader.api.FabricLoader.getInstance().isModLoaded("polyblur")}")
        }
        waitMs(2500)
        step("blur-defer-check") { mc ->
            if (net.fabricmc.loader.api.FabricLoader.getInstance().isModLoaded("polyblur")) {
                val pbOn = MotionBlur.polyBlurActive()
                info("blur-polyblur-state", "PolyBlur active=$pbOn status=${MotionBlur.status}")
                if (pbOn) check("blur-defers-to-polyblur", MotionBlur.status.startsWith("PolyBlur"), MotionBlur.status)
                // switch PolyBlur off through its own OneConfig tree, then Vesper's blur must take over
                setPolyBlur(false)
            } else info("blur-polyblur", "not installed")
        }
        waitMs(3500)
        step("blur-on-check") { check("blur-runs", MotionBlur.status == "on", MotionBlur.status) }
        // baseline + each mode x strength while the camera turns at 120 deg/s
        val fps = LinkedHashMap<String, Int>()
        for ((tag, mode, strength) in listOf(Triple("off", -1, 0f), Triple("blend-0", 0, 0f), Triple("blend-50", 0, 50f), Triple("blend-100", 0, 100f),
                Triple("camera-50", 1, 50f), Triple("camera-100", 1, 100f))) {
            step("blur-$tag-set") { if (mode < 0) VesperConfig.motionBlur = false else { VesperConfig.motionBlur = true; VesperConfig.motionBlurMode = mode; VesperConfig.motionBlurStrength = strength }; turnPerTick = 6f }
            waitMs(2200)
            step("blur-$tag-fps") { mc -> fps[tag] = mc.fps; info("blur-$tag", "fps=${mc.fps} status=${MotionBlur.status} passCpuMs=${f2(MotionBlur.lastFrameMs.toFloat())}") }
            waitMs(2000)
            step("blur-$tag-fps2") { mc -> fps[tag] = (fps[tag]!! + mc.fps) / 2 }
            // the turning shot, then stop at once: the still shot shows (almost) the same view, so their sharpness
            // ratio measures the blur and not the scenery
            shot("blur-$tag", 50)
            step("blur-$tag-stop") { turnPerTick = 0f }
            waitMs(900)
            shot("blur-$tag-still", 50)
        }
        step("blur-perf") {
            info("blur-fps", fps.entries.joinToString { "${it.key}=${it.value}" })
            val off = fps["off"] ?: 0; val on = fps["blend-100"] ?: 0
            // lavapipe draws everything on the CPU, so its fps say little about a GPU; what Vesper adds on the CPU
            // side per frame (recording the pass + copies) must stay tiny everywhere
            info("blur-perf-fps-software", "fps off=$off blend-100=$on (lavapipe: one pass + 2 full-screen copies rasterised on the CPU)")
            val sw = runCatching { com.mojang.blaze3d.systems.RenderSystem.getDevice().renderer }.getOrDefault("?")
            // a software OpenGL driver (llvmpipe) runs each call to completion on the calling thread, so there the
            // number is the whole software rasterisation, not the cost of recording the pass
            if (sw.contains("llvmpipe", true)) info("blur-perf-cpu", "CPU per frame ${f2(MotionBlur.lastFrameMs.toFloat())} ms on $sw (synchronous software GL)")
            else check("blur-perf-cpu-submit", MotionBlur.lastFrameMs < 1.0, "CPU per frame ${f2(MotionBlur.lastFrameMs.toFloat())} ms on $sw")
        }
        // only while turning: still camera -> no effect
        step("blur-turning-only") { VesperConfig.motionBlur = true; VesperConfig.motionBlurMode = 0; VesperConfig.motionBlurStrength = 100f; VesperConfig.motionBlurWhen = 1; turnPerTick = 0f }
        waitMs(1500)
        shot("blur-turning-only-still", 50)
        step("blur-turning-only-turn") { turnPerTick = 6f }
        waitMs(1500)
        shot("blur-turning-only-turning", 50)
        step("blur-turning-only-end") { turnPerTick = 0f; VesperConfig.motionBlurWhen = 0 }
        // menus: inventory and a chest, blur off and on behind them
        for (inMenus in listOf(false, true)) {
            step("blur-menus-$inMenus") { VesperConfig.motionBlurInMenus = inMenus; turnPerTick = 0f }
            act("inv-$inMenus") { listOf("key e", "sleep 1.5", "shot blur-inventory-menus-$inMenus") }
            step("inv-$inMenus-check") { mc -> check("blur-inventory-opens-$inMenus", mc.screen != null, "screen=${scr(mc)} blur=${MotionBlur.status}")
                if (!inMenus) check("blur-off-in-menus", MotionBlur.status == "menu open", MotionBlur.status) else check("blur-on-in-menus", MotionBlur.status == "on", MotionBlur.status) }
            act("inv-close-$inMenus") { listOf("key Escape", "sleep 1.0") }
            step("chest-$inMenus") { mc -> val inv: Inventory = mc.player!!.inventory
                mc.setScreen(ContainerScreen(ChestMenu.threeRows(1, inv), inv, Component.literal("Chest"))) }
            shot("blur-chest-menus-$inMenus", 1200)
            step("chest-close-$inMenus") { mc -> mc.setScreen(null) }
            waitMs(800)
        }
        act("pause-blur") { listOf("key Escape", "sleep 2.5", "shot blur-pause", "key Escape", "sleep 1.5") }
        step("blur-reset") { VesperConfig.motionBlur = false; VesperConfig.motionBlurInMenus = false; VesperConfig.motionBlurStrength = 50f; setPolyBlur(true) }
        waitMs(1000)
    }

    private fun setPolyBlur(on: Boolean) {
        runCatching {
            val t = ConfigManager.active().trees().firstOrNull { it.id?.contains("polyblur", true) == true } ?: return
            val p = t.getProp("isEnabled") ?: t.getProp("enabled") ?: return
            @Suppress("UNCHECKED_CAST") (p as Property<Any?>).set(on)
            info("polyblur-set", "enabled=$on")
        }.onFailure { info("polyblur-set", "failed: ${it.message}") }
    }

    // ------------------------------------------------------------------------------------------------ HUD editor
    private fun huds() = Huds.all().filter { !it.hidden && !it.locked && HudGeom.frame(it)[2] > 4 }
    private fun hudKey(h: Hud) = "hud:${h.id ?: h.title}"
    private fun px(v: Float) = v * HudGeom.pxPerUnit()

    private var anchored: Hud? = null
    private fun hudEditor() {
        var a: Hud? = null; var b: Hud? = null
        val saved = HashMap<Hud, FloatArray>()
        val savedAnchor = HashMap<Hud, String?>()
        step("hud-list") { _ ->
            val all = Huds.all()
            info("hud-elements", all.joinToString { "${it.title}(${Huds.owner(it)})@${f2(HudGeom.frame(it)[0])},${f2(HudGeom.frame(it)[1])} hidden=${it.hidden}" })
            val hs = huds()
            check("hud-multiple-elements", hs.size >= 2, "${hs.size} movable, from ${hs.map { Huds.owner(it) }.distinct()}")
            info("hud-anchors", all.filter { !it.anchorTargetId.isNullOrBlank() }.joinToString { "${it.title}->${it.anchorTargetId}" })
            // snapping is tested on free elements (no anchor), small enough to move around, not overlapping each other
            val free = hs.filter { it.anchorTargetId.isNullOrBlank() && HudGeom.frame(it)[2] < 200f && HudGeom.frame(it)[3] < 120f }
            a = free.getOrNull(0)
            b = free.drop(1).firstOrNull { o -> val fa = HudGeom.frame(a!!); val fo = HudGeom.frame(o); fo[0] > fa[0] + fa[2] || fo[0] + fo[2] < fa[0] || fo[1] > fa[1] + fa[3] || fo[1] + fo[3] < fa[1] }
            anchored = hs.firstOrNull { !it.anchorTargetId.isNullOrBlank() }
            for (h in all) { saved[h] = floatArrayOf(h.x, h.y, h.customScale); savedAnchor[h] = h.anchorTargetId }
            info("hud-a-b", "${a?.title} / ${b?.title}")
        }
        step("hud-open") { mc -> mc.setScreen(VcHudScreen()) }
        waitMs(2500)
        shot("hud-editor", 300)
        // 1. drag A so its centre lands 3 px off the screen centre: it must snap onto the centre line
        act("hud-snap-centre") { mc ->
            val h = a ?: return@act listOf()
            val f = HudGeom.frame(h); val (sw, sh) = HudGeom.screen()
            val cx = px(f[0] + f[2] / 2).toInt(); val cy = px(f[1] + f[3] / 2).toInt()
            val tx = (px(sw / 2) + 3).toInt(); val ty = (px(sh * 0.3f)).toInt()
            listOf("move $cx $cy", "sleep 0.3", "down", "sleep 0.15") + (1..12).map { i -> "move ${cx + (tx - cx) * i / 12} ${cy + (ty - cy) * i / 12}" } +
                listOf("sleep 0.4", "shot hud-snap-centre-guide", "up", "sleep 0.8")
        }
        step("hud-snap-centre-check") { val h = a ?: return@step; val f = HudGeom.frame(h); val (sw, _) = HudGeom.screen()
            check("hud-snap-to-centre", abs(f[0] + f[2] / 2 - sw / 2) < 0.75f, "frame centre ${f2(f[0] + f[2] / 2)} vs ${f2(sw / 2)}; frame=${f.joinToString { f2(it) }} x=${f2(h.x)} rel=${f2(h.relativeX)} section=${h.section} growth=${runCatching { h.effectiveGrowthAnchor }.getOrNull()} snapX=${runCatching { h.snapEdgeX }.getOrNull()}") }
        // 2. drag B so its left edge lands 3 px right of A's right edge, level with A: snaps edge to edge
        act("hud-snap-edge") { _ ->
            val ha = a ?: return@act listOf(); val hb = b ?: return@act listOf()
            val fa = HudGeom.frame(ha); val fb = HudGeom.frame(hb)
            val gx = px(fb[0] + 2).toInt(); val gy = px(fb[1] + fb[3] / 2).toInt()   // grab near B's left edge
            val tx = (px(fa[0] + fa[2]) + 3 + (gx - px(fb[0]))).toInt(); val ty = (px(fa[1] + fa[3] + 30)).toInt()
            listOf("move $gx $gy", "sleep 0.3", "down", "sleep 0.15") + (1..12).map { i -> "move ${gx + (tx - gx) * i / 12} ${gy + (ty - gy) * i / 12}" } +
                listOf("sleep 0.4", "shot hud-snap-edge-guide", "up", "sleep 0.8")
        }
        step("hud-snap-edge-check") { val fa = HudGeom.frame(a ?: return@step); val fb = HudGeom.frame(b ?: return@step)
            check("hud-snap-to-other-element", abs(fb[0] - (fa[0] + fa[2])) < 0.75f, "B.left ${f2(fb[0])} vs A.right ${f2(fa[0] + fa[2])}") }
        // 3. screen edge: drag A to 2 px from the left edge
        act("hud-snap-left") { _ ->
            val h = a ?: return@act listOf(); val f = HudGeom.frame(h)
            val gx = px(f[0] + f[2] / 2).toInt(); val gy = px(f[1] + f[3] / 2).toInt()
            val tx = (gx - px(f[0]) + 2).toInt()
            listOf("drag $gx $gy $tx $gy 12", "sleep 0.8")
        }
        step("hud-snap-left-check") { val f = HudGeom.frame(a ?: return@step); check("hud-snap-to-screen-edge", abs(f[0]) < 0.75f, "x ${f2(f[0])}") }
        // 3b. an element anchored to another (VanillaHUD stacks them) moves when dragged and leaves its anchor
        var cBefore = FloatArray(4)
        step("hud-anchored-before") { anchored?.let { cBefore = HudGeom.frame(it) } ?: info("hud-anchored", "no anchored element") }
        act("hud-anchored-drag") { _ ->
            val h = anchored ?: return@act listOf(); val f = HudGeom.frame(h)
            val gx = px(f[0] + f[2] / 2).toInt(); val gy = px(f[1] + f[3] / 2).toInt()
            listOf("drag $gx $gy ${gx - 150} ${gy - 120} 12", "sleep 0.8", "shot hud-anchored-moved")
        }
        step("hud-anchored-check") { val h = anchored ?: return@step; val f = HudGeom.frame(h)
            check("hud-anchored-element-drags", abs(f[0] - cBefore[0]) > 20 && h.anchorTargetId.isNullOrBlank(), "${h.title}: ${f2(cBefore[0])},${f2(cBefore[1])} -> ${f2(f[0])},${f2(f[1])} anchor=${h.anchorTargetId}") }
        // 4. keyboard: select A (click), Right x5 = +5, Shift+Right = +10
        var x0 = 0f
        act("hud-select") { _ -> val f = HudGeom.frame(a ?: return@act listOf()); listOf("move ${px(f[0] + f[2] / 2).toInt()} ${px(f[1] + f[3] / 2).toInt()}", "click", "sleep 0.5") }
        step("hud-keys-before") { x0 = HudGeom.frame(a ?: return@step)[0] }
        act("hud-keys") { listOf("key Right", "key Right", "key Right", "key Right", "key Right", "sleep 0.3", "key shift+Right", "sleep 0.6") }
        step("hud-keys-check") { val x = HudGeom.frame(a ?: return@step)[0]; check("hud-arrow-keys-move", abs(x - x0 - 15f) < 0.75f, "${f2(x0)} -> ${f2(x)}") }
        // 5. scale from the corner handle
        var s0 = 1f
        step("hud-scale-before") { s0 = a?.customScale ?: 1f }
        act("hud-scale") { _ -> val hr = r("hud-handle") ?: return@act listOf("log no handle"); val x = hr.center.x.toInt(); val y = hr.center.y.toInt()
            listOf("drag $x $y ${x + 60} ${y + 30} 12", "sleep 0.5", "shot hud-scaled") }
        step("hud-scale-check") { val s = a?.customScale ?: 0f; check("hud-scale-handle", s > s0 + 0.05f, "${f2(s0)} -> ${f2(s)}") }
        act("hud-scale-key") { listOf("key minus", "sleep 0.5") }
        step("hud-scale-key-check") { val s = a?.customScale ?: 0f; info("hud-scale-after-minus", f2(s)) }
        // 6. reset (R): default position + 100%
        act("hud-reset") { listOf("key r", "sleep 0.8", "shot hud-reset") }
        step("hud-reset-check") { val h = a ?: return@step; check("hud-reset", abs(h.customScale - 1f) < 0.01f && runCatching { h.isAtDefaultPosition }.getOrDefault(true), "scale ${f2(h.customScale)} default=${runCatching { h.isAtDefaultPosition }.getOrNull()}") }
        // 7. a known layout, then persistence: close, re-open, re-read from disk
        val expect = HashMap<Hud, FloatArray>()
        act("hud-place") { _ ->
            val h = a ?: return@act listOf(); val f = HudGeom.frame(h); val (sw, sh) = HudGeom.screen()
            val gx = px(f[0] + f[2] / 2).toInt(); val gy = px(f[1] + f[3] / 2).toInt()
            listOf("drag $gx $gy ${(px(sw * 0.62f)).toInt()} ${(px(sh * 0.4f)).toInt()} 12", "sleep 0.8")
        }
        step("hud-remember") { for (h in huds()) expect[h] = HudGeom.frame(h).copyOf(); for (h in huds()) Huds.save(h) }
        act("hud-close") { listOf("key Escape", "sleep 1.5") }
        step("hud-close-2") { mc -> (mc.screen as? VcScreen)?.closeNow() ?: mc.setScreen(null) }
        waitMs(1500)
        step("hud-reopen") { mc -> mc.setScreen(VcHudScreen()) }
        waitMs(2000)
        step("hud-persist-check") { _ ->
            val bad = expect.entries.filter { (h, f) -> val g = HudGeom.frame(h); abs(g[0] - f[0]) > 0.75f || abs(g[1] - f[1]) > 0.75f }
            check("hud-positions-survive-reopen", bad.isEmpty(), bad.joinToString { it.key.title ?: "?" })
            val h = a ?: return@step
            val t = h.tree
            val file = runCatching { ConfigManager.active().folder.resolve(t!!.id) }.getOrNull()
            val reread = runCatching { ConfigManager.active().getNoRegister(file) }.getOrNull()
            val rx = reread?.let { findProp(it, "relativeX") }?.get(); val ry = reread?.let { findProp(it, "relativeY") }?.get()
            fun near(v: Any?, w: Float) = (v as? Number)?.toFloat()?.let { abs(it - w) < 0.01f } == true
            check("hud-position-on-disk", near(rx, h.relativeX) && near(ry, h.relativeY), "file=${file?.fileName} disk=$rx,$ry live=${h.relativeX},${h.relativeY}")
        }
        shot("hud-reopened", 300)
        step("hud-close-3") { mc -> mc.setScreen(null) }
        waitMs(1500)
        // 8. in game: the element draws inside the frame the editor showed (shown vs hidden diff), GUI 3 then GUI 2
        // (an element that really draws something in a survival world; the hand-moved Health bar if there is one)
        var vis: Hud? = null
        step("hud-ingame-pick") { vis = anchored ?: huds().firstOrNull { it.title == "Hotbar" } ?: a; info("hud-ingame-element", vis?.title ?: "none") }
        for (gsc in listOf(3, 2)) {
            step("hud-gs$gsc") { mc -> if (mc.options.guiScale().get() != gsc) { mc.options.guiScale().set(gsc); mc.resizeDisplay() } }
            waitMs(2500)
            step("hud-gs$gsc-meta") { val h = vis ?: return@step; val f = HudGeom.frame(h); meta("hud-ingame-gs$gsc-shown ${hudKey(h).replace(' ', '_')} ${px(f[0]).toInt()} ${px(f[1]).toInt()} ${px(f[2]).toInt()} ${px(f[3]).toInt()}") }
            shot("hud-ingame-gs$gsc-shown", 300)
            step("hud-gs$gsc-hide") { vis?.hidden = true }
            shot("hud-ingame-gs$gsc-hidden", 600)
            step("hud-gs$gsc-unhide") { vis?.hidden = false }
        }
        step("hud-gs3-back") { mc -> mc.options.guiScale().set(3); mc.resizeDisplay() }
        waitMs(2000)
        // put every element back where it was
        step("hud-restore") { for ((h, v) in saved) { h.customScale = v[2]; h.setAbsolutePosition(v[0], v[1]); runCatching { h.anchorTargetId = savedAnchor[h] ?: "" }; Huds.save(h) }; Oc.flush() }
    }

    private fun findProp(t: Tree, id: String?): Property<*>? {
        if (id == null) return null
        t.getProp(id)?.let { return it }
        for (n in t.map.values) if (n is Tree) findProp(n, id)?.let { return it }
        return null
    }

    // ------------------------------------------------------------------------------------------------ VesperConfig
    private fun vc(mc: Minecraft) = mc.screen as? VcScreen

    private fun vesperConfig() {
        act("vc-rshift") { listOf("key Shift_R", "sleep 2.5") }
        step("vc-rshift-check") { mc -> check("vc-right-shift-opens", vc(mc) != null, "screen=${scr(mc)}") }
        shot("vc-mods", 600)
        val mods = ArrayList<ModEntry>()
        step("vc-mods-pick") { mc ->
            val st = vc(mc)?.st ?: return@step
            val withTree = st.mods.filter { it.tree != null && it.kind == ModEntry.Kind.ONECONFIG }
            info("vc-mods", withTree.joinToString { it.modId ?: it.id })
            mods += withTree.sortedBy { listOf("polysprint", "polytime", "vesper", "chatting", "vanillahud", "polyblur").indexOf(it.modId).let { i -> if (i < 0) 99 else i } }.take(6)
        }
        // per mod: open the page, then exercise each visible option with real input
        step("vc-mods-plan") {
            val extra = ArrayList<Step>()
            for (e in mods) extra += vcModSteps(e)
            for (s in extra.asReversed()) steps.addFirst(s)
        }
        // persistence through a close/re-open: one switch flipped by a real click, read back from disk
        var target: Pair<ModEntry, Property<*>>? = null
        var before: Any? = null
        step("vc-persist-pick") { mc ->
            val st = vc(mc)?.st ?: return@step
            target = mods.flatMap { e -> Oc.tabs(e.tree!!).firstOrNull()?.sections?.firstOrNull()?.rows.orEmpty().mapNotNull { (it as? Oc.Leaf)?.prop }
                .filter { Oc.kindOf(it) == Oc.Kind.SWITCH && !Oc.hidden(it) && !Oc.disabled(it) }.map { e to it } }.firstOrNull { it.first.modId != "vesper" }
            target?.let { before = it.second.get(); st.mod = null; st.query = ""; st.openMod(it.first) }
        }
        waitMs(1800)
        act("vc-persist-click") { target?.second?.let { p -> r("opt:${System.identityHashCode(p)}")?.let { b -> listOf("move ${b.center.x.toInt()} ${b.center.y.toInt()}", "click", "sleep 0.8") } } ?: listOf() }
        step("vc-persist-close") { mc -> vc(mc)?.closeNow() }
        waitMs(1500)
        step("vc-persist-disk") { _ ->
            val t = target ?: run { fail("vc-persist", "no switch"); return@step }
            val file = runCatching { ConfigManager.active().folder.resolve(t.first.tree!!.id) }.getOrNull()
            val disk = runCatching { ConfigManager.active().getNoRegister(file) }.getOrNull()?.let { findProp(it, t.second.id) }?.get()
            check("vc-switch-persists-to-disk", disk != null && disk != before && disk == t.second.get(), "${t.first.modId}/${t.second.id}: before=$before live=${t.second.get()} disk=$disk")
        }
        act("vc-reopen") { listOf("key Shift_R", "sleep 2.5") }
        step("vc-reopen-open") { mc -> val t = target ?: return@step; vc(mc)?.st?.openMod(t.first) }
        waitMs(1800)
        step("vc-reopen-check") { _ -> val t = target ?: return@step
            val vis = Probe.visualOf("opt:${System.identityHashCode(t.second)}")
            check("vc-switch-shows-saved-value-after-reopen", vis == t.second.get() && t.second.get() != before, "drawn=$vis live=${t.second.get()} before=$before")
            Oc.set(t.second, before); Oc.markDirty(t.first.tree!!); Oc.flush()
        }
        for (sec in listOf(dev.toprak.vesper.vconfig.VcSection.HUD, dev.toprak.vesper.vconfig.VcSection.KEYBINDS, dev.toprak.vesper.vconfig.VcSection.PROFILES,
                dev.toprak.vesper.vconfig.VcSection.ACCOUNTS, dev.toprak.vesper.vconfig.VcSection.VESPER)) {
            step("vc-page-${sec.name}") { mc -> vc(mc)?.st?.let { it.mod = null; it.section = sec } }
            shot("vc-page-${sec.name.lowercase()}", 1800)
        }
        act("vc-rshift-close") { listOf("key Shift_R", "sleep 1.5") }
        step("vc-rshift-close-check") { mc -> check("vc-right-shift-closes", mc.screen == null, "screen=${scr(mc)}"); if (mc.screen != null) mc.setScreen(null) }
        waitMs(1000)
    }

    private fun vcModSteps(e: ModEntry): List<Step> {
        val out = ArrayList<Step>()
        fun st(name: String, timeout: Long = 30_000, until: (Minecraft) -> Boolean = { true }, run: (Minecraft) -> Unit) { out += Step(name, timeout, until, run) }
        fun ac(name: String, cmds: (Minecraft) -> List<String>) {
            val idn = IntArray(1)
            st("act-$name", 120_000, { File(dir, "done-%03d-$name".format(idn[0])).exists() }) { mc ->
                idn[0] = ++seq
                File(dir, "act-%03d-$name".format(idn[0])).writeText(runCatching { cmds(mc) }.getOrDefault(emptyList()).joinToString("\n", postfix = "\n"))
            }
        }
        val tag = (e.modId ?: e.id).replace(Regex("[^A-Za-z0-9_.-]"), "_")
        st("vc-open-$tag") { mc -> vc(mc)?.st?.let { it.query = ""; it.mod = null; it.openMod(e) } }
        st("vc-wait-$tag", 4000, { System.currentTimeMillis() - curAt > 1800 }) {}
        val shotN = IntArray(1)
        ac("vc-shot-$tag") { listOf("shot vc-mod-$tag") }
        // the options on screen now, one sub-plan per option (at most 10 per mod)
        st("vc-opts-$tag") { mc ->
            val tree = e.tree ?: return@st
            val props = ArrayList<Property<*>>()
            fun walk(rows: List<Oc.Row>) { for (r in rows) when (r) { is Oc.Leaf -> props += r.prop; is Oc.Group -> { r.head?.let(props::add); walk(Oc.body(r.tree, r.head)) } } }
            Oc.tabs(tree).firstOrNull()?.sections?.forEach { walk(it.rows) }
            val h = mc.window.height
            val vis = props.filter { p -> !Oc.hidden(p) && !Oc.disabled(p) && r("opt:${System.identityHashCode(p)}")?.let { it.top > 60 && it.bottom < h - 20 } == true }
            val kinds = vis.groupBy { Oc.kindOf(it) }
            info("vc-$tag-options", kinds.entries.joinToString { "${it.key}=${it.value.size}" })
            val pick = (kinds[Oc.Kind.SWITCH].orEmpty().take(3) + kinds[Oc.Kind.CHECKBOX].orEmpty().take(2) + kinds[Oc.Kind.SLIDER].orEmpty().take(2) +
                kinds[Oc.Kind.DROPDOWN].orEmpty().take(2) + kinds[Oc.Kind.COLOR].orEmpty().take(1) + kinds[Oc.Kind.KEYBIND].orEmpty().take(1) +
                kinds[Oc.Kind.TEXT].orEmpty().take(1) + kinds[Oc.Kind.NUMBER].orEmpty().take(1) + kinds[Oc.Kind.RADIO].orEmpty().take(1)).take(12)
            val extra = ArrayList<Step>()
            for (p in pick) extra += vcOptionSteps(e, tag, p)
            for (s in extra.asReversed()) steps.addFirst(s)
        }
        return out
    }

    private fun vcOptionSteps(e: ModEntry, tag: String, p: Property<*>): List<Step> {
        val out = ArrayList<Step>()
        fun st(name: String, run: (Minecraft) -> Unit) { out += Step(name, 30_000, { true }, run) }
        fun ac(name: String, cmds: (Minecraft) -> List<String>) {
            val idn = IntArray(1)
            out += Step("act-$name", 120_000, { File(dir, "done-%03d-$name".format(idn[0])).exists() }) { mc ->
                idn[0] = ++seq
                File(dir, "act-%03d-$name".format(idn[0])).writeText(runCatching { cmds(mc) }.getOrDefault(emptyList()).joinToString("\n", postfix = "\n"))
            }
        }
        val key = "opt:${System.identityHashCode(p)}"
        val kind = Oc.kindOf(p)
        val name = "$tag/${p.id}".replace(Regex("[^A-Za-z0-9_./-]"), "_")
        val safe = name.replace('/', '_')
        var before: Any? = null
        fun box() = r(key)
        st("$safe-before") { before = copyOf(Oc.shown(p)) }
        when (kind) {
            Oc.Kind.SWITCH, Oc.Kind.CHECKBOX -> {
                ac("$safe-click") { box()?.let { b -> listOf("move ${b.center.x.toInt()} ${b.center.y.toInt()}", "sleep 0.25", "click", "sleep 0.35") } ?: listOf() }
                st("$safe-check") {
                    val v = Oc.shown(p); val vis = Probe.visualOf(key)
                    check("vc-${kind.name.lowercase()}[$name]", v != before && vis == v, "model $before -> $v, drawn $vis (0.35 s after the click)")
                }
                ac("$safe-click2") { box()?.let { b -> listOf("move ${b.center.x.toInt()} ${b.center.y.toInt()}", "click", "sleep 0.35") } ?: listOf() }
                st("$safe-check2") { check("vc-${kind.name.lowercase()}-back[$name]", Oc.shown(p) == before && Probe.visualOf(key) == before, "model ${Oc.shown(p)} drawn ${Probe.visualOf(key)}") }
            }
            Oc.Kind.SLIDER -> {
                ac("$safe-drag") { box()?.let { b -> val y = b.center.y.toInt(); val x1 = (b.left + b.width * 0.12f).toInt(); val x2 = (b.left + b.width * 0.62f).toInt()
                    listOf("drag $x1 $y $x2 $y 14", "sleep 0.5") } ?: listOf() }
                st("$safe-check") { check("vc-slider-drag[$name]", Oc.shown(p) != before, "$before -> ${Oc.shown(p)}") }
                var mid: Any? = null
                st("$safe-mid") { mid = Oc.shown(p) }
                ac("$safe-keys") { listOf("key Left", "sleep 0.2", "key Left", "sleep 0.5") }
                st("$safe-keys-check") { check("vc-slider-keys[$name]", Oc.shown(p) != mid, "$mid -> ${Oc.shown(p)}") }
            }
            Oc.Kind.DROPDOWN, Oc.Kind.RADIO -> {
                var idx0 = 0
                st("$safe-idx") { idx0 = Oc.choiceIndex(p) }
                ac("$safe-open") { box()?.let { b -> listOf("move ${b.center.x.toInt()} ${b.center.y.toInt()}", "click", "sleep 0.7", "shot vc-dropdown-$tag") } ?: listOf() }
                ac("$safe-pick") { val target = if (idx0 == 1) 0 else 1; xy("dd-item-$target")?.let { listOf("move $it", "sleep 0.2", "click", "sleep 0.4") }
                    ?: box()?.let { b -> listOf("move ${(b.left + b.width * 0.85f).toInt()} ${b.center.y.toInt()}", "click", "sleep 0.4") } ?: listOf() }
                st("$safe-check") { val i = Oc.choiceIndex(p); val vis = Probe.visualOf(key)
                    check("vc-${kind.name.lowercase()}[$name]", i != idx0 && (vis == null || vis == i), "index $idx0 -> $i, drawn $vis") }
            }
            Oc.Kind.COLOR -> {
                ac("$safe-open") { box()?.let { b -> val y = (b.top + 15 * Minecraft.getInstance().window.height / 720f).toInt(); listOf("move ${(b.right - 30).toInt()} $y", "click", "sleep 0.8", "shot vc-color-$tag") } ?: listOf() }
                ac("$safe-pick") { r("color-sv")?.let { s -> listOf("move ${(s.left + s.width * 0.8f).toInt()} ${(s.top + s.height * 0.3f).toInt()}", "click", "sleep 0.6") } ?: listOf("log no color picker") }
                st("$safe-check") { check("vc-color[$name]", Oc.shown(p).toString() != before.toString(), "$before -> ${Oc.shown(p)}") }
                ac("$safe-close") { box()?.let { b -> val y = (b.top + 15 * Minecraft.getInstance().window.height / 720f).toInt(); listOf("move ${(b.right - 30).toInt()} $y", "click", "sleep 0.5") } ?: listOf() }
            }
            Oc.Kind.KEYBIND -> {
                ac("$safe-record") { box()?.let { b -> listOf("move ${b.center.x.toInt()} ${b.center.y.toInt()}", "click", "sleep 0.6", "key k", "sleep 0.8") } ?: listOf() }
                st("$safe-check") { val kb = Oc.shown(p) as? OneConfigKeybind
                    check("vc-keybind[$name]", kb?.keyCodes?.contains(75) == true, "keys=${kb?.keyCodes?.toList()} before=${(before as? OneConfigKeybind)?.keyCodes?.toList()}") }
            }
            Oc.Kind.TEXT -> {
                ac("$safe-type") { box()?.let { b -> listOf("move ${b.center.x.toInt()} ${b.center.y.toInt()}", "click", "sleep 0.4", "clear", "type suite", "key Return", "sleep 0.6") } ?: listOf() }
                st("$safe-check") { check("vc-text[$name]", Oc.shown(p)?.toString() == "suite" || p.getMetadata<String>("regex") != null, "${Oc.shown(p)}") }
            }
            Oc.Kind.NUMBER -> {
                ac("$safe-type") { box()?.let { b -> listOf("move ${(b.left + b.width * 0.5f).toInt()} ${b.center.y.toInt()}", "click", "sleep 0.4", "clear", "type 3", "key Return", "sleep 0.6") } ?: listOf() }
                st("$safe-check") { val v = (Oc.shown(p) as? Number)?.toFloat(); val want = minOf(3f, Oc.max(p))
                    check("vc-number-typed[$name]", v != null && abs(v - want) < 0.011f, "$before -> ${Oc.shown(p)} (typed 3, max ${Oc.max(p)})") }
            }
            else -> {}
        }
        // put it back (through the same write path)
        st("$safe-restore") { mc ->
            val vs = vc(mc)?.st
            val tree = e.tree
            if (vs != null && tree != null && before != null && kind != Oc.Kind.KEYBIND) vs.write(p, before, tree)
            if (kind == Oc.Kind.KEYBIND && vs != null && tree != null) (before as? OneConfigKeybind)?.let { vs.writeKeybind(p, it.keyCodes?.clone(), it.mouseBtns?.clone(), it.mods, tree) }
        }
        return out
    }

    private fun copyOf(v: Any?): Any? = when (v) {
        is BooleanArray -> v.clone(); is IntArray -> v.clone(); is FloatArray -> v.clone()
        is OneConfigKeybind -> runCatching { v.copyWith(v.keyCodes?.clone(), v.mouseBtns?.clone(), v.mods) }.getOrDefault(v)
        // OneConfig updates a PolyColor property in place: keep a copy, not the live instance
        is org.polyfrost.compose.render.PolyColor -> org.polyfrost.compose.render.PolyColor(v.rawArgb, v.chroma, v.chromaSpeed)
        else -> v
    }
}
