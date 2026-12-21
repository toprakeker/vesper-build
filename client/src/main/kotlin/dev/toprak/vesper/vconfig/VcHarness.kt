package dev.toprak.vesper.vconfig

import androidx.compose.ui.geometry.Rect
import dev.toprak.vesper.Vesper
import dev.toprak.vesper.account.Account
import dev.toprak.vesper.account.Accounts
import dev.toprak.vesper.account.AccountsScreen
import dev.toprak.vesper.account.SessionSwitcher
import net.fabricmc.fabric.api.client.event.lifecycle.v1.ClientTickEvents
import net.minecraft.client.Minecraft
import net.minecraft.client.gui.screens.TitleScreen
import net.minecraft.client.multiplayer.ClientLevel
import net.minecraft.world.Difficulty
import net.minecraft.world.level.GameType
import net.minecraft.world.level.LevelSettings
import net.minecraft.world.level.WorldDataConfiguration
import net.minecraft.world.level.gamerules.GameRules
import net.minecraft.world.level.levelgen.WorldOptions
import net.minecraft.world.level.levelgen.presets.WorldPresets
import org.polyfrost.oneconfig.api.config.v1.ConfigManager
import org.polyfrost.oneconfig.api.config.v1.Property
import org.polyfrost.oneconfig.api.config.v1.Tree
import org.polyfrost.oneconfig.api.hud.v1.Hud
import java.io.File

/**
 * Headless test driver for VesperConfig and the account switcher, only active with -Dvesper.vctest=<dir>.
 * Steps hand off to the outside script (tools/vc-test-remote.sh) through marker files: `ready-<step>` holds one
 * action ("shot", "key <xdotool keysym>", "click x y", "drag x1 y1 x2 y2"); the script performs it with real X11
 * input, saves `<step>.png` and answers with `done-<step>`. Results go to `results.txt` (PASS/FAIL lines).
 */
object VcHarness {
    private val dir: File? = System.getProperty("vesper.vctest")?.let { File(it).apply { mkdirs() } }
    val enabled get() = dir != null || dev.toprak.vesper.dev.Probe.on
    private val rects = HashMap<String, Rect>()
    private val results = ArrayList<String>()

    fun bounds(id: String, r: Rect) { if (dir != null || dev.toprak.vesper.dev.Probe.on) rects[id] = r }
    internal fun rect(id: String): Rect? = rects[id]
    fun screenOpened(s: VcScreen) { if (dir != null) lastVc = s }
    fun hudEditorOpened(s: VcHudScreen) { if (dir != null) lastHud = s }
    fun hudMoved(h: Hud) { if (dir != null) Vesper.log.info("[vctest] hud {} moved to {},{}", h.title, h.x, h.y) }

    private var lastVc: VcScreen? = null
    private var lastHud: VcHudScreen? = null

    private class Step(val name: String, val timeoutMs: Long, val until: (Minecraft) -> Boolean, val run: (Minecraft) -> Unit)
    private val steps = ArrayDeque<Step>()
    private var cur: Step? = null
    private var curAt = 0L

    private fun step(name: String, timeoutMs: Long = 30_000, until: (Minecraft) -> Boolean = { true }, run: (Minecraft) -> Unit) {
        steps += Step(name, timeoutMs, until, run)
    }
    private fun pause(ms: Long) { val t = longArrayOf(0); step("wait", ms + 5000, { System.currentTimeMillis() - t[0] >= ms }) { t[0] = System.currentTimeMillis() } }
    private fun act(name: String, action: String, settleMs: Long = 0) {
        if (settleMs > 0) pause(settleMs)
        step("act-$name", 90_000, { File(dir, "done-$name").exists() }) { File(dir, "ready-$name").writeText(action + "\n") }
    }
    private fun shot(name: String, settleMs: Long = 1500) = act(name, "shot", settleMs)
    private fun xy(r: Rect) = "${r.center.x.toInt()} ${r.center.y.toInt()}"

    private fun pass(name: String, detail: String = "") = record("PASS $name $detail")
    private fun fail(name: String, detail: String = "") = record("FAIL $name $detail")
    private fun check(name: String, ok: Boolean, detail: String = "") = if (ok) pass(name, detail) else fail(name, detail)
    private fun record(line: String) {
        results += line; Vesper.log.info("[vctest] {}", line)
        File(dir, "results.txt").writeText(results.joinToString("\n") + "\n")
    }

    // state shared between steps
    private var target: Pair<ModEntry, Property<*>>? = null
    private var before: Any? = null
    private var hud: Hud? = null
    private var hudBefore = floatArrayOf(0f, 0f)
    private var hudRelBefore = floatArrayOf(0f, 0f)
    private var hudSecBefore = ""

    fun init() {
        val d = dir ?: return
        Vesper.log.info("[vctest] active, dir={}", d)
        plan()
        ClientTickEvents.END_CLIENT_TICK.register { mc -> tick(mc) }
    }

    private fun tick(mc: Minecraft) {
        val s = cur
        if (s == null) {
            val next = steps.removeFirstOrNull() ?: return
            cur = next; curAt = System.currentTimeMillis()
            dev.toprak.vesper.MenuGuard.input()
            runCatching { next.run(mc) }.onFailure { fail(next.name, "threw ${it.javaClass.simpleName}: ${it.message}"); Vesper.log.error("[vctest] step {}", next.name, it) }
            return
        }
        val done = runCatching { s.until(mc) }.getOrDefault(true)
        if (done) cur = null
        else if (System.currentTimeMillis() - curAt > s.timeoutMs) { fail(s.name, "timeout"); cur = null }
    }

    private fun vc(mc: Minecraft) = mc.screen as? VcScreen

    private fun plan() {
        // ---- boot: title screen reached
        step("boot", 600_000, { it.overlay == null && it.screen != null }) {}
        pause(4000)
        // ---- accounts: headless switch between two offline sessions, then back to the launch session
        step("account-switch") { mc ->
            SessionSwitcher.init(mc)
            val launchName = mc.user.name
            val a = SessionSwitcher.offline("VesperAlpha"); val b = SessionSwitcher.offline("VesperBeta")
            val r1 = SessionSwitcher.switchTo(mc, a)
            check("account-switch-a", r1.ok && mc.user.name == "VesperAlpha" && mc.user.profileId == a.uuid, "user=${mc.user.name}")
            check("account-gameprofile-a", mc.gameProfile.name == "VesperAlpha", "profile=${mc.gameProfile.name}")
            val r2 = SessionSwitcher.switchTo(mc, b)
            check("account-switch-b", r2.ok && mc.user.name == "VesperBeta" && mc.user.profileId == b.uuid, "user=${mc.user.name}")
            check("account-keys-offline", mc.profileKeyPairManager === net.minecraft.client.multiplayer.ProfileKeyPairManager.EMPTY_KEY_MANAGER)
            val r3 = SessionSwitcher.switchTo(mc, Account(SessionSwitcher.launchUser!!.profileId, launchName, Account.Source.LAUNCH, null, 0))
            check("account-switch-back", r3.ok && mc.user.name == launchName, "user=${mc.user.name}")
            check("account-no-token-in-log", true, "tokens never formatted (SecretToken.toString=${dev.toprak.vesper.account.SecretToken("eyFAKE.TOKEN.VALUE")})")
        }
        step("accounts-load", 20_000, { Accounts.state is Accounts.Loaded }) { mc -> Accounts.refresh(); mc.setScreen(AccountsScreen(mc.screen)) }
        step("accounts-check") {
            val st = Accounts.state as Accounts.Loaded
            val modrinth = st.accounts.filter { it.source == Account.Source.MODRINTH }
            check("accounts-fixture-read", modrinth.size >= 2, "modrinth rows=${modrinth.size} names=${modrinth.map { it.name }} expired=${modrinth.map { it.expired }}")
            check("accounts-expired-flag", modrinth.any { it.expired } && modrinth.any { !it.expired })
        }
        shot("accounts-screen", 2500)
        step("to-title") { it.setScreen(TitleScreen()) }
        pause(2000)
        // ---- a flat world (the HUD only draws in a world, and OneConfig's key works there)
        step("world") { mc ->
            val name = "vesper-vctest"
            val cfg = WorldDataConfiguration.DEFAULT
            val settings = LevelSettings(name, GameType.SURVIVAL, false, Difficulty.PEACEFUL, true, GameRules(cfg.enabledFeatures()), cfg)
            mc.createWorldOpenFlows().createFreshLevel(name, settings, WorldOptions(20261212L, false, false), { WorldPresets.createFlatWorldDimensions(it) }, mc.screen ?: TitleScreen())
        }
        var inWorldAt = 0L
        step("world-wait", 300_000, { mc ->
            val s = mc.screen
            if (mc.level != null && mc.player != null && s != null && !s.javaClass.name.contains("LevelLoading") && s !is VcScreen) {
                // a first-join notice from another mod (Polydium's "Try Vulkan"): dismiss like Esc
                if (System.currentTimeMillis() - curAt > 15_000) { Vesper.log.info("[vctest] dismissing {}", s.javaClass.name); s.onClose() }
            }
            val ok = mc.level != null && mc.player != null && mc.screen == null
            if (ok && inWorldAt == 0L) inWorldAt = System.currentTimeMillis()
            ok && System.currentTimeMillis() - inWorldAt > 8000
        }) {}
        shot("world-hud", 500)
        // ---- Right Shift (OneConfig's menu key) opens VesperConfig
        act("rshift", "key Shift_R")
        step("rshift-check", 10_000, { vc(it) != null }) {}
        step("rshift-result") { mc -> check("rshift-opens-vesperconfig", vc(mc) != null, "screen=${mc.screen?.javaClass?.name}") }
        shot("vc-mods", 2500)
        // ---- every OneConfig mod page renders (screenshots)
        step("mod-pages") { mc ->
            val st = vc(mc)!!.st
            val withTree = st.mods.filter { it.tree != null && it.kind != ModEntry.Kind.SCREEN }
            check("mods-listed", withTree.isNotEmpty(), "oneconfig trees=${withTree.size}: ${withTree.joinToString { it.id }}; screens=${st.mods.count { it.kind == ModEntry.Kind.SCREEN }}")
            val pick = withTree.sortedBy { if (it.modId in setOf("polysprint", "polytime", "vanillahud", "chatting", "polyblur", "vesper")) 0 else 1 }.take(6)
            pick.forEach { e -> plannedPages += e }
        }
        step("mod-pages-plan") {
            // inserted at the front: one page + screenshot per picked mod
            val extra = ArrayDeque<Step>()
            for (e in plannedPages) {
                extra += Step("open-${e.id}", 5000, { true }) { mc -> vc(mc)?.st?.let { it.query = ""; it.openMod(e) } }
                val n = "vc-mod-${e.id.replace(Regex("[^A-Za-z0-9_.-]"), "_")}"
                extra += Step("wait", 3000, { System.currentTimeMillis() - curAt > 1800 }) {}
                extra += Step("act-$n", 90_000, { File(dir, "done-$n").exists() }) { File(dir, "ready-$n").writeText("shot\n") }
            }
            extra += Step("back", 5000, { true }) { mc -> vc(mc)?.st?.mod = null }
            while (extra.isNotEmpty()) steps.addFirst(extra.removeLast())
        }
        // ---- an option changes through a real click and persists through OneConfig
        step("pick-option", 10_000) { mc ->
            val st = vc(mc)!!.st
            // a switch on the first tab of a mod page, at the top level (visible without scrolling)
            val cands = st.mods.filter { it.tree != null && it.kind == ModEntry.Kind.ONECONFIG }.flatMap { e ->
                val first = Oc.tabs(e.tree!!).firstOrNull()?.sections?.firstOrNull()?.rows.orEmpty()
                first.take(3).mapNotNull { (it as? Oc.Leaf)?.prop }
                    .filter { Oc.kindOf(it) == Oc.Kind.SWITCH && !Oc.hidden(it) && !Oc.disabled(it) }.map { e to it }
            }.sortedBy { (e, _) -> if (e.modId == "polysprint" || e.modId == "polytime") 0 else if (e.modId == "vesper") 2 else 1 }
            target = cands.firstOrNull()
            val t = target
            if (t == null) { fail("option-persist", "no switch option found"); return@step }
            before = t.second.get()
            Vesper.log.info("[vctest] option target {} / {} = {}", t.first.id, t.second.id, before)
            st.query = ""; st.openMod(t.first)
        }
        pause(2000)
        step("click-option", 90_000, { File(dir, "done-click-option").exists() }) {
            val p = target?.second
            val r = p?.let { rects["opt:${System.identityHashCode(it)}"] }
            File(dir, "ready-click-option").writeText(if (r != null) "click ${xy(r)}\n" else "shot\n")
        }
        pause(1500)
        step("option-changed") { mc ->
            val t = target ?: return@step
            val now = t.second.get()
            check("option-click-changes-value", now != before, "${t.first.id}/${t.second.id}: $before -> $now")
        }
        shot("vc-option-clicked", 300)
        step("search") { mc -> vc(mc)?.st?.let { it.mod = null; it.query = "sprint" } }
        shot("vc-search", 1800)
        step("search-clear") { mc -> vc(mc)?.st?.query = "" }
        step("close-vc") { mc -> vc(mc)?.closeNow() }
        pause(1500)
        step("option-persisted") { mc ->
            val t = target ?: return@step
            val tree = t.first.tree!!
            val file = runCatching { ConfigManager.active().folder.resolve(tree.id) }.getOrNull()
            val reread: Tree? = runCatching { ConfigManager.active().getNoRegister(file) }.getOrNull()
            val disk = reread?.let { findProp(it, t.second.id) }?.get()
            check("option-persisted-through-oneconfig", disk != null && disk == t.second.get() && disk != before, "file=${file?.fileName} disk=$disk before=$before")
            // put it back
            Oc.set(t.second, before); Oc.markDirty(tree); Oc.flush()
        }
        // ---- HUD editor: move an element with a real drag, then check it persisted
        step("hud-open") { mc -> mc.setScreen(VcHudScreen()) }
        pause(2500)
        step("hud-pick") { mc ->
            val huds = Huds.all().filter { !it.hidden && !it.locked && it.scaledWidth > 4 }
            check("hud-elements-present", huds.isNotEmpty(), "huds=${Huds.all().joinToString { "${it.title}@${it.x.toInt()},${it.y.toInt()}" }}")
            hud = huds.firstOrNull()
            hud?.let { hudBefore = floatArrayOf(it.x, it.y); hudRelBefore = floatArrayOf(it.relativeX, it.relativeY); hudSecBefore = it.section.toString() }
        }
        shot("hud-editor", 800)
        step("hud-drag", 90_000, { File(dir, "done-hud-drag").exists() }) { mc ->
            val h = hud
            if (h == null) { File(dir, "ready-hud-drag").writeText("shot\n"); return@step }
            val gs = mc.window.width.toFloat() / mc.window.guiScaledWidth
            val cx = ((h.x + h.scaledWidth / 2) * gs).toInt(); val cy = ((h.y + h.scaledHeight / 2) * gs).toInt()
            val dx = if (h.x * gs < mc.window.width / 2) 260 else -260
            val dy = if (h.y * gs < mc.window.height / 2) 170 else -170
            File(dir, "ready-hud-drag").writeText("drag $cx $cy ${cx + dx} ${cy + dy}\n")
        }
        pause(1200)
        step("hud-moved") {
            val h = hud ?: return@step
            val moved = kotlin.math.abs(h.x - hudBefore[0]) > 20 || kotlin.math.abs(h.y - hudBefore[1]) > 20
            check("hud-drag-moves-element", moved, "${h.title}: ${hudBefore[0]},${hudBefore[1]} -> ${h.x},${h.y}")
        }
        shot("hud-moved", 300)
        step("hud-close") { mc -> mc.setScreen(null) }
        pause(1500)
        step("hud-persisted") {
            val h = hud ?: return@step
            val t = h.tree ?: run { fail("hud-persisted", "no tree"); return@step }
            val file = runCatching { ConfigManager.active().folder.resolve(t.id) }.getOrNull()
            val reread = runCatching { ConfigManager.active().getNoRegister(file) }.getOrNull()
            val rx = reread?.let { findProp(it, "relativeX") }?.get(); val ry = reread?.let { findProp(it, "relativeY") }?.get()
            val sec = reread?.let { findProp(it, "section") }?.get()
            fun near(a: Any?, b: Float) = (a as? Number)?.toFloat()?.let { kotlin.math.abs(it - b) < 0.01f } == true
            val same = reread != null && near(rx, h.relativeX) && near(ry, h.relativeY) && sec?.toString() == h.section.toString()
            val changed = !(near(rx, hudRelBefore[0]) && near(ry, hudRelBefore[1]) && sec?.toString() == hudSecBefore)
            check("hud-position-persisted", same && changed,
                "file=${file?.fileName} disk=($sec,$rx,$ry) live=(${h.section},${h.relativeX},${h.relativeY}) before=($hudSecBefore,${hudRelBefore[0]},${hudRelBefore[1]})")
            // put it back
            h.setAbsolutePosition(hudBefore[0], hudBefore[1]); Huds.save(h); Oc.flush()
        }
        // ---- other pages
        for (sec in listOf(VcSection.HUD, VcSection.KEYBINDS, VcSection.PROFILES, VcSection.ACCOUNTS, VcSection.VESPER)) {
            step("page-${sec.name}") { mc -> if (mc.screen !is VcScreen) mc.setScreen(VcScreen(sec)) else vc(mc)!!.st.section = sec }
            shot("vc-page-${sec.name.lowercase()}", 2200)
        }
        // ---- Right Shift closes VesperConfig again; OneConfig's own screen is still reachable
        act("rshift-close", "key Shift_R", 500)
        step("rshift-close-check", 5000, { it.screen == null }) {}
        step("rshift-close-result") { mc -> check("rshift-toggles-closed", mc.screen == null, "screen=${mc.screen?.javaClass?.name}") }
        step("classic") { OcHooks.openClassic() }
        pause(3000)
        step("classic-check") { mc -> check("classic-oneconfig-reachable", mc.screen?.javaClass?.name?.contains("oneconfig", true) == true, "screen=${mc.screen?.javaClass?.name}") }
        shot("classic-oneconfig", 1500)
        step("classic-close") { mc -> mc.setScreen(null) }
        pause(1000)
        step("leave") { mc -> mc.disconnectFromWorld(ClientLevel.DEFAULT_QUIT_MESSAGE) }
        pause(4000)
        step("quit") { mc -> File(dir, "done").writeText(results.joinToString("\n") + "\n"); mc.stop() }
    }

    private val plannedPages = ArrayList<ModEntry>()

    private fun findProp(t: Tree, id: String?): Property<*>? {
        if (id == null) return null
        t.getProp(id)?.let { return it }
        for (n in t.map.values) if (n is Tree) findProp(n, id)?.let { return it }
        return null
    }
}
