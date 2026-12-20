package dev.toprak.vesper.dev

import dev.toprak.vesper.Vesper
import dev.toprak.vesper.VesperConfig
import dev.toprak.vesper.account.AccountsScreen
import dev.toprak.vesper.ui.HeroLook
import dev.toprak.vesper.ui.VesperMenuScreen
import dev.toprak.vesper.ui.VesperPauseScreen
import dev.toprak.vesper.ui.create.VesperCreateWorldScreen
import dev.toprak.vesper.ui.servers.VesperServersScreen
import dev.toprak.vesper.ui.settings.VesperSettingsScreen
import dev.toprak.vesper.ui.worlds.VesperWorldsScreen
import dev.toprak.vesper.vconfig.HudGeom
import dev.toprak.vesper.vconfig.Huds
import dev.toprak.vesper.vconfig.VcHudScreen
import dev.toprak.vesper.vconfig.VcScreen
import dev.toprak.vesper.vconfig.VcSection
import net.fabricmc.fabric.api.client.screen.v1.Screens
import net.minecraft.client.Minecraft
import net.minecraft.client.gui.components.AbstractWidget
import net.minecraft.client.gui.screens.TitleScreen
import net.minecraft.client.multiplayer.ServerData
import net.minecraft.client.multiplayer.ServerList
import net.minecraft.network.chat.contents.TranslatableContents
import org.lwjgl.glfw.GLFW
import java.io.File
import kotlin.math.abs

/**
 * Public-release QA tour (-Dvesper.suite.part=qa, tools/suite-remote.sh with QA_* env). What a new public player
 * meets, with real X11 input: first launch (vanilla onboarding screen first), keyboard navigation and Esc/back on
 * every page, unicode / long / § text in world and server names and text fields, every page at several window sizes
 * (the window is resized in game), several languages and GUI scales, and the bug classes Toprak found on his PC
 * (mouse-look, slider drag, switch redraw, HUD editor drag) at every GUI scale. Screenshots: `qa-<tag>-<page>`.
 *
 * Properties: vesper.qa.sizes=1920x1080,854x480,... (window sizes for the page tour), vesper.qa.langs=tr_tr,...
 * (languages for the page tour), vesper.qa.scales=1,2,4,0 (GUI scales: page tour + slider/switch/look checks),
 * vesper.qa.world=true (in-world part: pause, HUD editor drag at each scale, VesperConfig over the game),
 * vesper.qa.fresh=true (expect the first-launch onboarding screen).
 */
internal object QaTour {
    private fun list(p: String) = System.getProperty(p)?.split(',', '+')?.map { it.trim() }?.filter { it.isNotEmpty() }.orEmpty()
    private val sizes = list("vesper.qa.sizes")
    private val langs = list("vesper.qa.langs")
    private val scales = list("vesper.qa.scales").mapNotNull { it.toIntOrNull() }
    private val world = System.getProperty("vesper.qa.world") == "true"
    private val fresh = System.getProperty("vesper.qa.fresh") == "true"
    private val interact = System.getProperty("vesper.qa.interact") != "false"

    const val LONG_WORLD = "Çağrı'nın Şövalye Kalesi — 日本語のワールド — Мой мир с очень длинным названием"
    const val GOLD_SERVER = "§6§lGolden §r§bRealm §7(§aonline§7)"
    const val LONG_SERVER = "A server whose name is far too long to ever fit on one line of any list in any window size at all"
    const val TR_SERVER = "Türkçe Sunucu İğüşöç ı"
    const val TYPED_SERVER = "Sunucu ğüşıöç İ"
    const val UNI_SERVER = "Şükrü'nün Sunucusu İı — Сервер 日本"

    /** Types [s] through the game's character event path (what GLFW's char callback hands the screen). */
    fun typeChars(mc: Minecraft, s: String) {
        val sc = mc.screen ?: return
        s.codePoints().forEach { cp -> runCatching { sc.charTyped(net.minecraft.client.input.CharacterEvent(cp, 0)) } }
    }

    // --------------------------------------------------------------------------------------------- helpers
    internal var tag = "boot"

    /** Screenshot named after the window size / scale / language at the moment it is taken. */
    internal fun Suite.shotQ(page: String, settleMs: Long = 900) = act("shot-$page") { listOf("sleep ${settleMs / 1000.0}", "shot qa-$tag-$page") }

    /** Resize the game window (GLFW), then remember where it sits so moves land on it. */
    internal fun Suite.resize(w: Int, h: Int) {
        step("qa-resize-${w}x$h") { mc ->
            // before the resize: the new layout reports fresh bounds (clearing after the wait threw them away again,
            // so a page resized while open looked unclickable)
            Harness.clearBounds("")
            runCatching { mc.window.setWindowed(w, h); GLFW.glfwSetWindowPos(mc.window.handle(), 0, 0) }.onFailure { info("qa-resize", "setWindowed failed: ${it.message}") }
        }
        waitMs(2500)
        step("qa-resize-${w}x$h-check") { mc ->
            val x = IntArray(1); val y = IntArray(1)
            runCatching { GLFW.glfwGetWindowPos(mc.window.handle(), x, y) }
            originX = x[0]; originY = y[0]
            info("qa-window", "asked ${w}x$h, got ${mc.window.width}x${mc.window.height} at ${x[0]},${y[0]} gui ${mc.window.guiScale}")
            meta("window ${mc.window.width} ${mc.window.height} ${x[0]} ${y[0]}")
            tag = "${mc.window.width}x${mc.window.height}"
        }
    }

    internal fun Suite.toMenu() {
        step("qa-to-menu") { mc -> Vesper.open(mc) } // always a fresh menu: its controls report their bounds again
        waitMs(1800)
    }

    internal fun Suite.open(name: String, make: (Minecraft) -> net.minecraft.client.gui.screens.Screen) {
        step("qa-open-$name") { mc -> mc.setScreen(make(mc)) }
        waitMs(1800)
    }

    internal fun vanillaButton(s: net.minecraft.client.gui.screens.Screen, vararg keys: String): AbstractWidget? =
        Screens.getButtons(s).firstOrNull { w -> (w.message.contents as? TranslatableContents)?.key in keys && w.visible }

    /** Clicks a vanilla widget by real input (GUI coordinates * scale + window origin). */
    internal fun Suite.clickWidget(mc: Minecraft, w: AbstractWidget?): List<String> {
        w ?: return listOf("log no widget")
        val s = mc.window.guiScale
        val x = ((w.x + w.width / 2.0) * s).toInt() + originX; val y = ((w.y + w.height / 2.0) * s).toInt() + originY
        return listOf("move $x $y", "sleep 0.3", "click", "sleep 1.5")
    }

    // --------------------------------------------------------------------------------------------- plan
    fun plan(s: Suite) = with(s) {
        step("qa-boot", 600_000, { it.overlay == null && it.screen != null }) {}
        waitMs(5000)
        step("qa-boot-info") { mc ->
            info("qa-first-screen", mc.screen?.javaClass?.name ?: "none")
            info("qa-gui-scale", "option ${mc.options.guiScale().get()} window ${mc.window.guiScale} ${mc.window.width}x${mc.window.height}")
            info("qa-language", mc.languageManager.selected)
            info("qa-mods", net.fabricmc.loader.api.FabricLoader.getInstance().allMods.size.toString())
            VesperConfig.reducedMotion = false
        }
        shotQ("first-screen", 300)
        if (fresh) {
            // a brand-new instance: the game's accessibility onboarding comes first; Continue must lead to the Vesper menu
            act("qa-onboarding-continue") { mc -> val sc = mc.screen
                if (sc == null || sc is VesperMenuScreen) listOf("log no onboarding screen") else clickWidget(mc, vanillaButton(sc, "gui.continue")) + listOf("sleep 2.5") }
            step("qa-onboarding-check") { mc -> check("qa-fresh-onboarding-leads-to-vesper", mc.screen is VesperMenuScreen, "screen=${scr(mc)}") }
            shotQ("after-onboarding", 1500)
        } else step("qa-boot-check") { mc -> check("qa-boot-vesper-menu", mc.screen is VesperMenuScreen, "screen=${scr(mc)}") }
        step("qa-oneconfig-toast") { mc -> info("qa-toasts", runCatching { mc.toastManager.javaClass.getDeclaredField("visibleToasts").let { f -> f.isAccessible = true; (f.get(mc.toastManager) as List<*>).size.toString() } }.getOrDefault("?")) }
        resize0()
        if (interact) { fixtures(); keyboardAndBack(); textInput() }
        for (sz in sizes) { val (w, h) = sz.split('x').map(String::toInt); resize(w, h); pageTour(full = true); lookCheck() }
        if (sizes.isNotEmpty()) resize(bootW, bootH)
        for (gs in scales) scaleTour(gs)
        for (l in langs) langTour(l)
        if (langs.isNotEmpty()) setLang("en_us")
        if (world) worldPart()
        QaDeep.plan(this)
        quit()
    }

    internal var bootW = 1920
    internal var bootH = 1080
    private fun Suite.resize0() {
        step("qa-origin") { mc ->
            bootW = mc.window.width; bootH = mc.window.height
            val x = IntArray(1); val y = IntArray(1)
            runCatching { GLFW.glfwGetWindowPos(mc.window.handle(), x, y) }
            originX = x[0]; originY = y[0]; tag = "${mc.window.width}x${mc.window.height}"
            meta("window ${mc.window.width} ${mc.window.height} ${x[0]} ${y[0]}")
        }
    }

    // ---- fixtures: a world and saved servers with names a public player really has
    private fun Suite.fixtures() {
        step("qa-servers-fixture") { mc ->
            val l = ServerList(mc); l.load()
            for ((n, ip) in listOf(GOLD_SERVER to "127.0.0.1:25598", LONG_SERVER to "very.long.subdomain.of.a.server.example.invalid:25599", TR_SERVER to "localhost:25597")) {
                if ((0 until l.size()).none { l.get(it).name == n }) l.add(ServerData(n, ip, ServerData.Type.OTHER), false)
            }
            l.save(); info("qa-servers", "${l.size()} saved")
        }
        step("qa-world-fixture") { mc ->
            val cfg = net.minecraft.world.level.WorldDataConfiguration.DEFAULT
            val settings = net.minecraft.world.level.LevelSettings(LONG_WORLD, net.minecraft.world.level.GameType.SURVIVAL, false, net.minecraft.world.Difficulty.PEACEFUL, true,
                net.minecraft.world.level.gamerules.GameRules(cfg.enabledFeatures()), cfg)
            mc.createWorldOpenFlows().createFreshLevel("qa-world", settings, net.minecraft.world.level.levelgen.WorldOptions(20261215L, false, false),
                { net.minecraft.world.level.levelgen.presets.WorldPresets.createFlatWorldDimensions(it) }, mc.screen ?: TitleScreen())
        }
        joinWait("qa-fixture")
        leaveWorld()
        step("qa-after-leave") { mc -> check("qa-leave-world-lands-on-vesper", mc.screen is VesperMenuScreen, "screen=${scr(mc)}") }
        waitMs(1500)
    }

    // ---- keyboard: arrows/Tab/Enter on the menu, Esc on every page and dialog
    private fun Suite.keyboardAndBack() {
        toMenu()
        shotQ("menu-world-card", 600)
        act("qa-kb-tab") { listOf("key Tab", "sleep 0.5", "shot qa-$tag-kb-tab-1", "key Tab", "sleep 0.5", "shot qa-$tag-kb-tab-2", "key Tab", "sleep 0.5", "shot qa-$tag-kb-tab-3") }
        toMenu()
        // first arrow lands on the primary action ("Continue" the fixture world): Enter must play it
        step("qa-kb-reset") { mc -> mc.setScreen(VesperMenuScreen()) }
        waitMs(2500)
        act("qa-kb-arrow") { listOf("move 2 2", "key Down", "sleep 0.5", "shot qa-$tag-kb-primary-focus") }
        act("qa-kb-enter") { listOf("key Return", "sleep 3") }
        step("qa-kb-enter-check") { mc -> check("qa-keyboard-enter-plays", mc.level != null || mc.screen?.javaClass?.name?.contains("LevelLoading") == true || mc.screen?.javaClass?.name?.contains("GenericMessage") == true, "screen=${scr(mc)} level=${mc.level != null}") }
        joinWait("qa-kb")
        act("qa-kb-esc-pause") { listOf("key Escape", "sleep 2.5", "shot qa-$tag-kb-pause") }
        step("qa-kb-pause-check") { mc -> check("qa-esc-in-world-opens-vesper-pause", mc.screen is VesperPauseScreen, "screen=${scr(mc)}") }
        act("qa-kb-pause-arrow") { listOf("key Down", "sleep 0.5", "shot qa-$tag-kb-pause-focus", "key Escape", "sleep 2") }
        step("qa-kb-pause-esc-check") { mc -> check("qa-esc-closes-pause", mc.screen == null, "screen=${scr(mc)}") }
        leaveWorld()
        toMenu()
        // Esc on each page goes back to the menu; on a dialog it only closes the dialog
        for ((name, make) in listOf<Pair<String, (Minecraft) -> net.minecraft.client.gui.screens.Screen>>(
            "worlds" to { mc -> dev.toprak.vesper.ScreenSwaps.worlds(mc.screen) },
            "servers" to { mc -> dev.toprak.vesper.ScreenSwaps.servers(mc.screen) },
            "settings" to { mc -> dev.toprak.vesper.ScreenSwaps.settings(mc.screen) },
            "accounts" to { mc -> AccountsScreen(mc.screen) },
        )) {
            open(name, make)
            act("qa-esc-$name") { listOf("key Escape", "sleep 2") }
            step("qa-esc-$name-check") { mc -> check("qa-esc-$name-to-menu", mc.screen is VesperMenuScreen, "screen=${scr(mc)}") }
        }
        open("servers-d") { mc -> dev.toprak.vesper.ScreenSwaps.servers(mc.screen) }
        act("qa-dialog-open") { click("servers-add", 1.2) + listOf("shot qa-$tag-servers-add-dialog") }
        act("qa-dialog-esc") { listOf("key Escape", "sleep 1.2", "shot qa-$tag-servers-dialog-closed") }
        step("qa-dialog-esc-check") { mc -> check("qa-esc-closes-dialog-only", mc.screen is VesperServersScreen, "screen=${scr(mc)}") }
        act("qa-dialog-esc2") { listOf("key Escape", "sleep 2") }
        step("qa-dialog-esc2-check") { mc -> check("qa-esc-after-dialog-to-menu", mc.screen is VesperMenuScreen, "screen=${scr(mc)}") }
        // create world: Esc returns to where it was opened from (the worlds page)
        open("worlds-c") { mc -> dev.toprak.vesper.ScreenSwaps.worlds(mc.screen) }
        act("qa-create-open") { click("worlds-create", 3.0) }
        waitFor("qa-create", 30_000) { it.screen is VesperCreateWorldScreen }
        act("qa-create-esc") { listOf("sleep 1", "key Escape", "sleep 2.5") }
        step("qa-create-esc-check") { mc -> check("qa-esc-create-to-worlds", mc.screen is VesperWorldsScreen, "screen=${scr(mc)}") }
        // settings -> VesperConfig link -> Esc comes back to settings
        open("settings-v") { mc -> dev.toprak.vesper.ScreenSwaps.settings(mc.screen) }
        act("qa-settings-vesper") { click("settings-vesper", 1.0) }
        act("qa-settings-vc") { click("link-Mod settings (VesperConfig)", 2.5) }
        step("qa-settings-vc-check") { mc -> check("qa-settings-link-opens-vc", mc.screen is VcScreen, "screen=${scr(mc)}") }
        act("qa-vc-esc") { listOf("key Escape", "sleep 2") }
        step("qa-vc-esc-check") { mc -> check("qa-esc-vc-back-to-settings", mc.screen is VesperSettingsScreen, "screen=${scr(mc)}") }
        toMenu()
        // Mods: Mod Menu's list when installed, otherwise VesperConfig; Esc comes back to the menu
        act("qa-nav-mods") { click("nav-Mods", 2.5) + listOf("shot qa-$tag-nav-mods") }
        step("qa-nav-mods-check") { mc ->
            val modmenu = net.fabricmc.loader.api.FabricLoader.getInstance().isModLoaded("modmenu")
            val name = mc.screen?.javaClass?.name ?: "none"
            check("qa-nav-mods-opens", if (modmenu) name.contains("modmenu") else mc.screen is VcScreen, "modmenu=$modmenu screen=$name")
        }
        act("qa-nav-mods-esc") { listOf("key Escape", "sleep 2") }
        step("qa-nav-mods-esc-check") { mc -> check("qa-esc-mods-to-menu", mc.screen is VesperMenuScreen, "screen=${scr(mc)}"); if (mc.screen !is VesperMenuScreen) Vesper.open(mc) }
        waitMs(1200)
        // Settings > Video > More video settings: the game's screen or the one a renderer mod (Sodium) puts there
        open("settings-more") { mc -> dev.toprak.vesper.ScreenSwaps.settings(mc.screen) }
        act("qa-more-video") { click("settings-video", 1.0) + (r("settings-content")?.let { c -> listOf("move ${c.center.x.toInt() + originX} ${(c.top + c.height * 0.6f).toInt() + originY}", "wheel down 30", "sleep 1.2") } ?: listOf()) }
        act("qa-more-video-open") { click("link-More video settings", 2.5) + listOf("shot qa-$tag-more-video") }
        step("qa-more-video-check") { mc -> val n = mc.screen?.javaClass?.name ?: "none"
            check("qa-more-video-opens-a-video-screen", mc.screen !is VesperSettingsScreen && mc.screen != null, n) }
        act("qa-more-video-esc") { listOf("key Escape", "sleep 2.5") }
        step("qa-more-video-back") { mc -> check("qa-more-video-returns-to-settings", mc.screen is VesperSettingsScreen, "screen=${scr(mc)}") }
        toMenu()
        // Right Shift on the menu opens VesperConfig, Esc closes it back to the menu
        act("qa-rshift") { listOf("key Shift_R", "sleep 2.5", "shot qa-$tag-vc-first-open") }
        step("qa-rshift-check") { mc -> check("qa-right-shift-opens-vc-on-menu", mc.screen is VcScreen, "screen=${scr(mc)}") }
        act("qa-rshift-esc") { listOf("key Escape", "sleep 2") }
        step("qa-rshift-esc-check") { mc -> check("qa-esc-vc-to-menu", mc.screen is VesperMenuScreen, "screen=${scr(mc)}") }
    }

    // ---- text fields: unicode typed into a dialog is saved as typed; search with Turkish letters
    private fun Suite.textInput() {
        open("servers-t") { mc -> dev.toprak.vesper.ScreenSwaps.servers(mc.screen) }
        act("qa-type-add") { click("servers-add", 1.2) }
        act("qa-type-fill") { click("dialog-name", 0.3) + listOf("clear", "type $TYPED_SERVER", "sleep 0.4") + click("dialog-address", 0.3) +
            listOf("clear", "type 127.0.0.1:25596", "sleep 0.5", "shot qa-$tag-typed-unicode") + click("dialog-confirm", 1.5) }
        step("qa-type-check") { mc -> val l = ServerList(mc).apply { load() }; val names = (0 until l.size()).map { l.get(it).name }
            info("qa-unicode-typed-xdotool", "xdotool typed '$TYPED_SERVER', saved: ${names.lastOrNull()} (xdotool can't type non-ASCII reliably on Xvfb: see the vanilla control below)") }
        // the game's own character path (GLFW char callback -> KeyboardHandler -> Screen.charTyped), one code point at a
        // time, into a Vesper dialog field: Turkish, Cyrillic and CJK must arrive and be saved exactly as typed
        act("qa-type-add2") { click("servers-add", 1.2) + click("dialog-name", 0.3) + listOf("clear") }
        step("qa-type-chars") { mc -> typeChars(mc, UNI_SERVER) }
        waitMs(600)
        act("qa-type-chars-addr") { click("dialog-address", 0.3) + listOf("clear", "type 127.0.0.1:25595", "sleep 0.5", "shot qa-$tag-typed-unicode-chars") + click("dialog-confirm", 1.5) }
        step("qa-type-chars-check") { mc -> val l = ServerList(mc).apply { load() }; val names = (0 until l.size()).map { l.get(it).name }
            check("qa-unicode-typed-saved", names.contains(UNI_SERVER), names.joinToString(" | ")) }
        // control: the same text typed into a plain vanilla EditBox tells a test-tool limit from a Vesper bug
        step("qa-type-probe") { mc -> mc.setScreen(TypeProbe()) }
        waitMs(800)
        act("qa-type-probe-type") { listOf("type $TYPED_SERVER", "sleep 0.6") }
        step("qa-type-probe-check") { mc -> val v = (mc.screen as? TypeProbe)?.box?.value
            info("qa-unicode-vanilla-editbox", "xdotool into a vanilla EditBox: '$v' (typed '$TYPED_SERVER')")
            (mc.screen as? TypeProbe)?.box?.value = ""; typeChars(mc, UNI_SERVER)
            info("qa-unicode-vanilla-editbox-chars", "char events into a vanilla EditBox: '${(mc.screen as? TypeProbe)?.box?.value}'")
            mc.setScreen(dev.toprak.vesper.ScreenSwaps.servers(VesperMenuScreen())) }
        waitMs(1500)
        act("qa-search-tr") { click("servers-search", 0.3) + listOf("type ğüş", "sleep 0.8", "shot qa-$tag-search-turkish", "clear") }
        shotQ("servers-fixtures", 3000)
        act("qa-select-gold") { (Harness.boundsIds().firstOrNull { it == "server-127.0.0.1:25598" }?.let { click(it, 1.0) } ?: listOf("log no gold")) + listOf("shot qa-$tag-servers-gold") }
        act("qa-select-long") { (Harness.boundsIds().firstOrNull { it.startsWith("server-very.long") }?.let { click(it, 1.0) } ?: listOf("log no long")) + listOf("shot qa-$tag-servers-long") }
        step("qa-type-cleanup") { mc -> val l = ServerList(mc); l.load(); (0 until l.size()).map { l.get(it) }.filter { it.ip == "127.0.0.1:25596" || it.ip == "127.0.0.1:25595" }.forEach { l.remove(it) }; l.save() }
        toMenu()
    }

    // ---- every page at the current window size
    private fun Suite.pageTour(full: Boolean) {
        toMenu()
        shotQ("menu", 1500)
        act("qa-$tag-seg") { click("seg-1", 1.0) + listOf("shot qa-$tag-menu-multiplayer") + click("seg-0", 0.6) }
        act("qa-$tag-hover-classic") { hover("icon-Classic menu") + listOf("shot qa-$tag-menu-hover-icon") }
        open("worlds") { mc -> dev.toprak.vesper.ScreenSwaps.worlds(mc.screen) }
        shotQ("worlds", 1500)
        if (full) {
            // (no fixture world when the interactive part is off: then there is no dialog to open, and an Esc would leave the page)
            act("qa-$tag-world-delete-dialog") { val id = Harness.boundsIds().firstOrNull { it.startsWith("world-qa-world") }
                if (id == null) listOf("log no fixture world") else click(id, 0.6) + click("world-delete", 1.0) + listOf("shot qa-$tag-worlds-delete-dialog", "key Escape", "sleep 0.8") }
            act("qa-$tag-create") { click("worlds-create", 3.0) }
            waitFor("qa-$tag-create", 30_000) { it.screen is VesperCreateWorldScreen }
            waitMs(1200)
            for (i in 0..2) act("qa-$tag-create-tab-$i") { click("create-tab-$i", 0.9) + listOf("shot qa-$tag-create-$i") }
            act("qa-$tag-create-back") { listOf("key Escape", "sleep 2") }
        }
        toMenu()
        open("servers") { mc -> dev.toprak.vesper.ScreenSwaps.servers(mc.screen) }
        shotQ("servers", 2500)
        if (full) act("qa-$tag-servers-direct") { click("servers-direct", 1.2) + listOf("shot qa-$tag-servers-direct", "key Escape", "sleep 0.8") }
        open("settings") { mc -> dev.toprak.vesper.ScreenSwaps.settings(mc.screen) }
        for (sec in if (full) listOf("video", "audio", "controls", "accessibility", "motion", "vesper", "other") else listOf("video", "vesper"))
            act("qa-$tag-settings-$sec") { click("settings-$sec", 1.0) + listOf("shot qa-$tag-settings-$sec") }
        step("qa-$tag-vc") { mc -> mc.setScreen(VcScreen()) }
        waitMs(2200)
        shotQ("vc-mods", 300)
        if (full) for (sec in listOf(VcSection.VESPER, VcSection.HUD, VcSection.KEYBINDS, VcSection.PROFILES)) {
            step("qa-$tag-vc-${sec.name}") { mc -> (mc.screen as? VcScreen)?.st?.let { it.mod = null; it.section = sec } }
            shotQ("vc-${sec.name.lowercase()}", 1500)
        }
        step("qa-$tag-vc-close") { mc -> (mc.screen as? VcScreen)?.closeNow() }
        waitMs(1000)
        if (full) {
            open("accounts") { mc -> AccountsScreen(mc.screen) }
            shotQ("accounts", 800)
            step("qa-$tag-classic") { mc -> Vesper.openClassic(mc) }
            waitMs(2000)
            shotQ("classic-title", 300)
            step("qa-$tag-classic-restore") { VesperConfig.mainMenu = true }
        }
        toMenu()
    }

    // ---- mouse-look: the cursor straight above the head means "facing the viewer" at this window size too
    private fun Suite.lookCheck() {
        val pt = IntArray(2)
        step("qa-$tag-look-plan") { mc ->
            val b = r("hero") ?: run { info("qa-$tag-look", "no hero (window too small or player hidden)"); pt[0] = -1; return@step }
            val e = HeroLook.eye(b.left, b.top, b.width, b.height)
            pt[0] = e[0].toInt(); pt[1] = (e[1] - b.height * 0.25f).toInt().coerceAtLeast(4)
        }
        act("qa-$tag-look-move") { if (pt[0] < 0) listOf() else listOf("move ${pt[0] + originX} ${pt[1] + originY}", "sleep 1.0", "shot qa-$tag-look-above") }
        step("qa-$tag-look-check") { if (pt[0] >= 0) { val p = Harness.pose; check("qa-$tag-look-above-head-faces-viewer", abs(p[3]) < 1.5f && p[1] < -3f, "yaw ${f2(p[3])} pitch ${f2(p[1])}") } }
    }

    // ---- GUI scale: pages + the input bug classes at this scale
    private fun Suite.scaleTour(gs: Int) {
        step("qa-gs$gs") { mc -> mc.options.guiScale().set(gs); mc.resizeDisplay(); Harness.clearBounds(""); tag = "${mc.window.width}x${mc.window.height}-gs$gs"; info("qa-gs", "option $gs -> window scale ${mc.window.guiScale}") }
        waitMs(1500)
        pageTour(full = false)
        lookCheck()
        // a real slider drag in Settings (FOV) changes the option
        open("settings-gs") { mc -> dev.toprak.vesper.ScreenSwaps.settings(mc.screen) }
        act("qa-gs$gs-video") { click("settings-video", 1.0) }
        var fov0 = 0
        step("qa-gs$gs-fov0") { mc -> fov0 = mc.options.fov().get() }
        act("qa-gs$gs-fov-drag") { r("slider-FOV")?.let { b -> val y = b.center.y.toInt() + originY
            val (x1, x2) = if (fov0 > 90) (b.left + b.width * 0.8f).toInt() to (b.left + b.width * 0.2f).toInt() else (b.left + b.width * 0.2f).toInt() to (b.left + b.width * 0.8f).toInt()
            listOf("drag ${x1 + originX} $y ${x2 + originX} $y 12", "sleep 0.6") } ?: listOf("log no FOV slider") }
        step("qa-gs$gs-fov-check") { mc -> check("qa-gs$gs-settings-slider-drag", mc.options.fov().get() != fov0, "$fov0 -> ${mc.options.fov().get()}"); mc.options.fov().set(fov0) }
        // a Vesper switch click redraws at once
        act("qa-gs$gs-vesper") { click("settings-vesper", 1.0) }
        var v0 = false
        step("qa-gs$gs-sw0") { v0 = VesperConfig.pauseMenu }
        act("qa-gs$gs-sw") { click("toggle-Vesper pause menu", 0.45) }
        step("qa-gs$gs-sw-check") { check("qa-gs$gs-settings-switch-redraws", VesperConfig.pauseMenu != v0 && Probe.visualOf("toggle-Vesper pause menu") == VesperConfig.pauseMenu, "model $v0 -> ${VesperConfig.pauseMenu}, drawn ${Probe.visualOf("toggle-Vesper pause menu")}"); VesperConfig.pauseMenu = v0 }
        // the classic title screen's way back is on screen and clickable at this scale
        step("qa-gs$gs-classic") { mc -> Vesper.openClassic(mc) }
        waitFor("qa-gs$gs-classic-btn") { it.screen is TitleScreen && Harness.classicButtonGui != null }
        act("qa-gs$gs-classic-click") { mc -> val (gx, gy) = Harness.classicButtonGui!!; val sc = mc.window.guiScale
            val x = (gx * sc).toInt() + originX; val y = (gy * sc).toInt() + originY
            val on = x - originX in 0 until mc.window.width && y - originY in 0 until mc.window.height
            if (!on) listOf("log off screen") else listOf("move $x $y", "sleep 0.5", "shot qa-$tag-classic-hover", "click", "sleep 2.5") }
        step("qa-gs$gs-classic-check") { mc -> check("qa-gs$gs-classic-vesper-button", mc.screen is VesperMenuScreen, "screen=${scr(mc)}"); VesperConfig.mainMenu = true }
        toMenu()
        step("qa-gs-restore") { mc -> mc.options.guiScale().set(3); mc.resizeDisplay() }
        waitMs(1200)
    }

    private fun Suite.setLang(code: String) {
        step("qa-lang-$code") { mc ->
            mc.options.languageCode = code
            mc.languageManager.setSelected(code)
            mc.reloadResourcePacks()
        }
        waitMs(1500)
        waitFor("qa-lang-$code-reload", 240_000) { it.overlay == null }
        waitMs(2000)
        step("qa-lang-$code-check") { mc -> Harness.clearBounds(""); info("qa-lang", "now ${mc.languageManager.selected} screen=${scr(mc)}") }
    }

    private fun Suite.langTour(code: String) {
        setLang(code)
        step("qa-lang-tag-$code") { mc -> tag = "${mc.window.width}x${mc.window.height}-$code" }
        pageTour(full = true)
    }

    // ---- in world: pause, HUD editor drag at every GUI scale, VesperConfig over the game
    private fun Suite.worldPart() {
        toMenu()
        step("qa-world-join") { mc -> runCatching { mc.createWorldOpenFlows().openWorld("qa-world") { mc.setScreen(VesperMenuScreen()) } } }
        joinWait("qa-world")
        for (gs in (listOf(3) + scales).distinct()) {
            step("qa-w-gs$gs") { mc -> mc.options.guiScale().set(gs); mc.resizeDisplay(); tag = "${mc.window.width}x${mc.window.height}-gs$gs-world" }
            waitMs(1500)
            act("qa-w-gs$gs-pause") { listOf("key Escape", "sleep 2.5", "shot qa-$tag-pause") }
            step("qa-w-gs$gs-pause-check") { mc -> check("qa-gs$gs-pause-is-vesper", mc.screen is VesperPauseScreen, "screen=${scr(mc)}") }
            if (gs == 3) {
                // Mod settings from the pause menu: Esc comes back to the pause menu, not into the running game
                act("qa-w-pause-vc") { click("pause-tile-Mod settings", 2.0) }
                step("qa-w-pause-vc-check") { mc -> check("qa-pause-mod-settings-opens-vc", mc.screen is VcScreen, "screen=${scr(mc)}") }
                act("qa-w-pause-vc-esc") { listOf("key Escape", "sleep 2.5") }
                step("qa-w-pause-vc-back") { mc -> check("qa-esc-vc-back-to-pause", mc.screen is VesperPauseScreen, "screen=${scr(mc)}")
                    val tiles = Harness.boundsIds().filter { it.startsWith("pause-tile-") }
                    info("qa-pause-tiles", tiles.joinToString())
                    if (mc.screen !is VesperPauseScreen) mc.setScreen(VesperPauseScreen()) }
                waitMs(1500)
            }
            act("qa-w-gs$gs-resume") { click("pause-resume", 2.0) }
            step("qa-w-gs$gs-resumed") { mc -> check("qa-gs$gs-resume-click", mc.screen == null, "screen=${scr(mc)}") }
            // HUD editor: drag the first free element by ~1/6 of the screen; it must move and land where dropped
            val before = FloatArray(4); var picked: org.polyfrost.oneconfig.api.hud.v1.Hud? = null
            val pos0 = FloatArray(2); val anchor0 = arrayOfNulls<String>(1)
            step("qa-w-gs$gs-hud-open") { mc ->
                val all = Huds.all().filter { !it.hidden && !it.locked && HudGeom.frame(it)[2] in 4f..240f && HudGeom.frame(it)[3] < 120f }
                // something the player sees in a fresh survival world first (VanillaHUD's hearts / hotbar)
                picked = listOf("Health", "Hotbar", "Hunger", "Experience").firstNotNullOfOrNull { t -> all.firstOrNull { it.title == t } }
                    ?: all.firstOrNull { it.anchorTargetId.isNullOrBlank() } ?: all.firstOrNull()
                picked?.let { HudGeom.frame(it).copyInto(before); pos0[0] = it.x; pos0[1] = it.y; anchor0[0] = it.anchorTargetId }
                info("qa-gs$gs-hud-picked", picked?.title ?: "none (no OneConfig HUD element; HUD editor shows an empty state)")
                mc.setScreen(VcHudScreen())
            }
            waitMs(2200)
            shotQ("hud-editor", 300)
            val moved = IntArray(2)
            act("qa-w-gs$gs-hud-drag") { mc -> val h = picked ?: return@act listOf(); val f = HudGeom.frame(h); val ppu = HudGeom.pxPerUnit()
                val cx = (f[0] * ppu + f[2] * ppu / 2).toInt(); val cy = (f[1] * ppu + f[3] * ppu / 2).toInt()
                // toward the middle of the screen, so no edge clamps the move
                moved[0] = (if (cx < mc.window.width / 2) 1 else -1) * mc.window.width / 6
                moved[1] = (if (cy < mc.window.height / 2) 1 else -1) * mc.window.height / 7
                val gx = cx + originX; val gy = cy + originY
                listOf("drag $gx $gy ${gx + moved[0]} ${gy + moved[1]} 12", "sleep 0.8", "shot qa-$tag-hud-dragged") }
            step("qa-w-gs$gs-hud-check") { _ -> val h = picked ?: return@step; val f = HudGeom.frame(h); val ppu = HudGeom.pxPerUnit()
                val wx = moved[0] / ppu; val wy = moved[1] / ppu; val dx = f[0] - before[0]; val dy = f[1] - before[1]
                // 1:1 with the pointer; snapping may pull it a few units onto a guide
                check("qa-gs$gs-hud-drag-moves-1to1", abs(dx - wx) < 8f && abs(dy - wy) < 8f, "${h.title}: moved ${f2(dx)},${f2(dy)} units, pointer ${f2(wx)},${f2(wy)}") }
            act("qa-w-gs$gs-hud-esc") { listOf("key Escape", "sleep 1.5") }
            step("qa-w-gs$gs-hud-restore") { mc -> picked?.let { it.setAbsolutePosition(pos0[0], pos0[1]); runCatching { it.anchorTargetId = anchor0[0] ?: "" }; Huds.save(it) }; if (mc.screen != null) mc.setScreen(null) }
            waitMs(1000)
            act("qa-w-gs$gs-vc") { listOf("key Shift_R", "sleep 2.5", "shot qa-$tag-vc-ingame") }
            step("qa-w-gs$gs-vc-check") { mc -> check("qa-gs$gs-vc-opens-in-game", mc.screen is VcScreen, "screen=${scr(mc)}") }
            act("qa-w-gs$gs-vc-close") { listOf("key Shift_R", "sleep 1.5") }
            step("qa-w-gs$gs-vc-closed") { mc -> if (mc.screen != null) mc.setScreen(null) }
            waitMs(800)
        }
        step("qa-w-gs-restore") { mc -> mc.options.guiScale().set(3); mc.resizeDisplay() }
        waitMs(1000)
        leaveWorld()
    }
}

/** A bare vanilla screen with one EditBox: what the game itself receives from typed text. */
internal class TypeProbe : net.minecraft.client.gui.screens.Screen(net.minecraft.network.chat.Component.literal("type probe")) {
    var box: net.minecraft.client.gui.components.EditBox? = null
    override fun init() {
        val b = net.minecraft.client.gui.components.EditBox(font, width / 2 - 120, height / 2 - 10, 240, 20, net.minecraft.network.chat.Component.literal("probe"))
        b.setMaxLength(200)
        addRenderableWidget(b)
        setInitialFocus(b)
        box = b
    }
}
