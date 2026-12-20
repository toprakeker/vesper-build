package dev.toprak.vesper.dev

import dev.toprak.vesper.ScreenSwaps
import dev.toprak.vesper.Vesper
import dev.toprak.vesper.VesperConfig
import dev.toprak.vesper.account.AccountsScreen
import dev.toprak.vesper.ui.VesperMenuScreen
import dev.toprak.vesper.ui.VesperPauseScreen
import dev.toprak.vesper.ui.create.VesperCreateWorldScreen
import dev.toprak.vesper.ui.servers.VesperServersScreen
import dev.toprak.vesper.ui.settings.VesperSettingsScreen
import dev.toprak.vesper.ui.worlds.VesperWorldsScreen
import dev.toprak.vesper.vconfig.OcHooks
import dev.toprak.vesper.vconfig.VcScreen
import dev.toprak.vesper.vconfig.VcSection
import net.fabricmc.fabric.api.client.rendering.v1.hud.HudElementRegistry
import net.fabricmc.fabric.api.client.screen.v1.ScreenEvents
import net.fabricmc.fabric.api.client.screen.v1.Screens
import net.minecraft.client.Minecraft
import net.minecraft.client.gui.screens.DeathScreen
import net.minecraft.client.gui.screens.DisconnectedScreen
import net.minecraft.client.gui.screens.Screen
import net.minecraft.client.gui.screens.multiplayer.JoinMultiplayerScreen
import net.minecraft.client.gui.screens.options.OptionsScreen
import net.minecraft.client.gui.screens.worldselection.SelectWorldScreen
import net.minecraft.resources.Identifier
import java.io.File
import java.lang.management.ManagementFactory
import java.util.Locale

/**
 * Deep in-game QA (2026-12-20, docs/QA-CLIENT-2026-12-20.md), on top of [QaTour]. Properties:
 * - vesper.qa.deep=true: a page resized WHILE it is open (then a real click on it), server join errors and the
 *   disconnect screen's way back, resource reload and fullscreen toggle on the menu and over the pause menu, and in a
 *   world F1, F3, chat, inventory, the settings hub from the pause menu, death + respawn, a double click on "Save and quit".
 * - vesper.qa.perf=true: frame interval + screen render time of every Vesper screen against its vanilla screen.
 * - vesper.qa.soak=<minutes>: page and pause cycling with heap (after GC) and thread samples (leaks).
 * - vesper.qa.persist=set|verify: settings changed by real input in one run must be there after a restart (second run
 *   in the same game dir, tools/suite-remote.sh KEEP=1).
 */
internal object QaDeep {
    private val deep = System.getProperty("vesper.qa.deep") == "true"
    /** vesper.qa.deep=vc: only VesperConfig resized while open (a quick re-check). */
    private val deepVc = System.getProperty("vesper.qa.deep") == "vc"
    private val perf = System.getProperty("vesper.qa.perf") == "true"
    private val soak = System.getProperty("vesper.qa.soak")?.toIntOrNull() ?: 0
    private val persist = System.getProperty("vesper.qa.persist") ?: ""

    fun plan(s: Suite) = with(s) {
        if (deep || perf || soak > 0) QaPerf.init()
        if (persist == "verify") persistVerify()
        if (deep) { titleDeep(); worldDeep() }
        if (deepVc) vcResize()
        if (perf) perfPart()
        if (soak > 0) soakPart(soak)
        if (persist == "set") persistSet()
    }

    private fun mods() = net.fabricmc.loader.api.FabricLoader.getInstance()

    // ------------------------------------------------------------------------------------------ title side
    private fun Suite.titleDeep() = with(QaTour) {
        // a page resized while it is open: same screen afterwards (no breaker, no vanilla fallback), and a real click
        // on one of its controls lands (bounds from the new layout)
        val pages = listOf<Triple<String, (Minecraft) -> Screen, String>>(
            Triple("menu", { _ -> VesperMenuScreen() }, "nav-Settings"),
            Triple("worlds", { mc -> ScreenSwaps.worlds(mc.screen) }, "worlds-create"),
            Triple("servers", { mc -> ScreenSwaps.servers(mc.screen) }, "servers-add"),
            Triple("settings", { mc -> ScreenSwaps.settings(mc.screen) }, "settings-audio"),
            Triple("vc", { mc -> VcScreen(parent = mc.screen) }, ""),
            Triple("accounts", { mc -> AccountsScreen(mc.screen) }, ""),
        )
        for ((name, make, control) in pages) {
            toMenu()
            val cls = arrayOfNulls<Class<*>>(1)
            open("rz-$name") { mc -> make(mc).also { cls[0] = it.javaClass } }
            shotQ("rz-$name-before", 400)
            for ((w, h) in listOf(854 to 480, 2560 to 1440, bootW to bootH)) {
                resize(w, h)
                step("qa-rz-$name-${w}x$h-check") { mc -> check("qa-resize-open-$name-${w}x$h-stays", mc.screen?.javaClass == cls[0], "screen=${scr(mc)}") }
                shotQ("rz-$name-after", 600)
                if (name == "vc") {
                    waitMs(2500)
                    shotQ("rz-vc-settled", 300)
                    step("qa-rz-vc-${w}x$h-panel") { mc -> val p = dev.toprak.vesper.vconfig.VcHarness.rect("vc-panel")
                        val sc = mc.screen
                        // the panel is min(1120 dp, window - 64 dp) wide: it must take most of a small window
                        val frac = if (p == null) -1f else p.width / mc.window.width
                        info("qa-rz-vc-panel", "window ${mc.window.width}x${mc.window.height} screen ${sc?.width}x${sc?.height} panel ${p?.width?.toInt()}x${p?.height?.toInt()} at ${p?.left?.toInt()},${p?.top?.toInt()}")
                        check("qa-resize-open-vc-${w}x$h-panel-refits", p != null && (frac > 0.7f || p.width > 1000f), "panel ${p?.width?.toInt()} of ${mc.window.width} px") }
                }
            }
            if (control.isNotEmpty()) {
                act("qa-rz-$name-click") { click(control, 2.0) }
                step("qa-rz-$name-click-check") { mc ->
                    val ok = when (name) {
                        "menu" -> mc.screen is VesperSettingsScreen
                        "worlds" -> mc.screen is VesperCreateWorldScreen || mc.screen?.javaClass?.simpleName == "CreateWorldScreen"
                        "servers" -> Harness.bounds("dialog-card") != null
                        "settings" -> Harness.boundsIds().any { it.startsWith("slider-") && it.contains("Volume", true) }
                        else -> true
                    }
                    check("qa-resize-open-$name-click-after-resize", ok, "screen=${scr(mc)}")
                }
                shotQ("rz-$name-clicked", 300)
                act("qa-rz-$name-esc") { listOf("key Escape", "sleep 1.5", "key Escape", "sleep 1.5") }
            }
        }
        // resize while a dialog is open: the dialog stays, the page stays
        toMenu()
        open("rz-dialog") { mc -> ScreenSwaps.servers(mc.screen) }
        act("qa-rz-dialog-open") { click("servers-add", 1.2) }
        resize(854, 480)
        step("qa-rz-dialog-check") { mc -> check("qa-resize-dialog-stays-open", mc.screen is VesperServersScreen && Harness.bounds("dialog-card") != null, "screen=${scr(mc)} dialog=${Harness.bounds("dialog-card")}") }
        shotQ("rz-dialog-854", 400)
        resize(bootW, bootH)
        act("qa-rz-dialog-esc") { listOf("key Escape", "sleep 1", "key Escape", "sleep 1.5") }

        // server join errors: a closed port and an unknown host, then the error screen's own button must lead back
        for ((label, prefix) in listOf("refused" to "server-127.0.0.1:25598", "unknown-host" to "server-very.long")) {
            toMenu()
            open("join-$label") { mc -> ScreenSwaps.servers(mc.screen) }
            waitMs(1200)
            act("qa-join-$label-select") { (Harness.boundsIds().firstOrNull { it.startsWith(prefix) }?.let { click(it, 0.8) } ?: listOf("log no $prefix")) }
            act("qa-join-$label-join") { click("server-join", 0.5) }
            waitFor("qa-join-$label-error", 40_000) { it.screen is DisconnectedScreen }
            step("qa-join-$label-error-check") { mc -> check("qa-join-$label-shows-disconnect-screen", mc.screen is DisconnectedScreen, "screen=${scr(mc)}") }
            shotQ("join-$label-error", 600)
            act("qa-join-$label-back") { mc -> val sc = mc.screen ?: return@act listOf("log no screen")
                clickWidget(mc, Screens.getButtons(sc).firstOrNull { it.visible && it.active }) }
            waitMs(1500)
            step("qa-join-$label-back-check") { mc -> check("qa-join-$label-back-to-vesper-servers", mc.screen is VesperServersScreen, "screen=${scr(mc)}") }
            shotQ("join-$label-back", 600)
        }

        // resource reload (F3+T) and fullscreen (F11) with the Vesper menu open
        toMenu()
        step("qa-reload-menu") { mc -> mc.reloadResourcePacks() }
        waitMs(1000)
        waitFor("qa-reload-menu-done", 240_000) { it.overlay == null }
        waitMs(2500)
        step("qa-reload-menu-check") { mc -> check("qa-resource-reload-keeps-vesper-menu", mc.screen is VesperMenuScreen, "screen=${scr(mc)}") }
        shotQ("reload-menu", 300)
        act("qa-fullscreen-on") { listOf("key F11") }
        waitMs(3000)
        step("qa-fullscreen-on-check") { mc -> Harness.clearBounds(""); originX = 0; originY = 0
            check("qa-fullscreen-keeps-vesper-menu", mc.screen is VesperMenuScreen, "screen=${scr(mc)} fs=${mc.window.isFullscreen} ${mc.window.width}x${mc.window.height}") }
        shotQ("fullscreen-menu", 800)
        act("qa-fullscreen-hover") { hover("nav-Worlds", 0.5) + listOf("shot qa-$tag-fullscreen-hover") }
        act("qa-fullscreen-off") { listOf("key F11") }
        waitMs(3000)
        resize(bootW, bootH)
        step("qa-fullscreen-off-check") { mc -> check("qa-fullscreen-off-keeps-vesper-menu", mc.screen is VesperMenuScreen, "screen=${scr(mc)} ${mc.window.width}x${mc.window.height}") }
    }

    private fun Suite.vcResize() = with(QaTour) {
        for (from in listOf(VcSection.MODS, VcSection.HUD)) {
            toMenu()
            open("vcr-${from.name}") { mc -> VcScreen(from, parent = mc.screen) }
            for ((w, h) in listOf(854 to 480, 2560 to 1440, bootW to bootH)) {
                resize(w, h)
                waitMs(1500)
                shotQ("vcr-${from.name.lowercase()}", 300)
                step("qa-vcr-${from.name}-${w}x$h") { mc -> val p = dev.toprak.vesper.vconfig.VcHarness.rect("vc-panel")
                    val frac = if (p == null) -1f else p.width / mc.window.width
                    info("qa-vcr-panel", "window ${mc.window.width}x${mc.window.height} panel ${p?.width?.toInt()}x${p?.height?.toInt()} section ${(mc.screen as? VcScreen)?.st?.section}")
                    check("qa-resize-open-vc-${from.name}-${w}x$h-panel-refits", mc.screen is VcScreen && p != null && (frac > 0.7f || p.width > 1000f) &&
                        (mc.screen as VcScreen).st.section == from, "panel ${p?.width?.toInt()} of ${mc.window.width} px, screen=${scr(mc)}") }
            }
        }
    }

    // ------------------------------------------------------------------------------------------ in a world
    private fun Suite.worldDeep() = with(QaTour) {
        toMenu()
        step("qa-dw-join") { mc -> runCatching { mc.createWorldOpenFlows().openWorld("qa-world") { mc.setScreen(VesperMenuScreen()) } } }
        joinWait("qa-dw")
        step("qa-dw-tag") { mc -> tag = "${mc.window.width}x${mc.window.height}-world"; Harness.clearBounds("") }
        // F1: no HUD, Esc still gives the Vesper pause menu, F1 again restores
        act("qa-dw-f1") { listOf("move 5 5", "key F1", "sleep 1", "shot qa-$tag-f1") }
        step("qa-dw-f1-check") { mc -> check("qa-f1-hides-gui", mc.options.hideGui, "hideGui=${mc.options.hideGui}") }
        act("qa-dw-f1-pause") { listOf("key Escape", "sleep 2.5", "shot qa-$tag-f1-pause") }
        step("qa-dw-f1-pause-check") { mc -> check("qa-f1-pause-is-vesper", mc.screen is VesperPauseScreen, "screen=${scr(mc)}") }
        act("qa-dw-f1-off") { listOf("key Escape", "sleep 1.5", "key F1", "sleep 0.8") }
        // F3 debug overlay under the pause menu
        act("qa-dw-f3") { listOf("key F3", "sleep 1", "shot qa-$tag-f3", "key Escape", "sleep 2.5", "shot qa-$tag-f3-pause") }
        step("qa-dw-f3-check") { mc -> check("qa-f3-pause-is-vesper", mc.screen is VesperPauseScreen, "screen=${scr(mc)}") }
        act("qa-dw-f3-off") { listOf("key Escape", "sleep 1.5", "key F3", "sleep 0.8") }
        // F3+Esc: a pause without the menu stays vanilla
        act("qa-dw-f3esc") { listOf("keydown F3", "key Escape", "keyup F3", "sleep 1.5", "shot qa-$tag-f3esc") }
        step("qa-dw-f3esc-check") { mc -> check("qa-f3-esc-stays-vanilla", mc.screen != null && mc.screen !is VesperPauseScreen, "screen=${scr(mc)}") }
        act("qa-dw-f3esc-close") { listOf("key Escape", "sleep 1.5") }
        step("qa-dw-f3esc-closed") { mc -> if (mc.screen != null) mc.setScreen(null) }
        // chat and inventory over the live HUD
        act("qa-dw-chat") { listOf("key t", "sleep 1", "type hello vesper", "sleep 0.6", "shot qa-$tag-chat") }
        step("qa-dw-chat-check") { mc -> check("qa-chat-opens", mc.screen is net.minecraft.client.gui.screens.ChatScreen, "screen=${scr(mc)}") }
        act("qa-dw-chat-esc") { listOf("key Escape", "sleep 1") }
        act("qa-dw-inv") { listOf("key e", "sleep 1.2", "shot qa-$tag-inventory") }
        step("qa-dw-inv-check") { mc -> check("qa-inventory-opens", mc.screen is net.minecraft.client.gui.screens.inventory.AbstractContainerScreen<*>, "screen=${scr(mc)}") }
        act("qa-dw-inv-esc") { listOf("key Escape", "sleep 1") }
        // motion blur on: sharp under the inventory by default
        step("qa-dw-blur-on") { VesperConfig.motionBlur = true }
        act("qa-dw-blur-inv") { listOf("key e", "sleep 1.2", "shot qa-$tag-inventory-blur", "key Escape", "sleep 0.8") }
        step("qa-dw-blur-off") { VesperConfig.motionBlur = false }
        // the settings hub from the pause menu: everything vanilla's in-world Options has must be reachable
        act("qa-dw-pause") { listOf("key Escape", "sleep 2.5") }
        act("qa-dw-options") { click("pause-tile-Options", 2.0) }
        step("qa-dw-options-check") { mc -> check("qa-pause-options-is-vesper-settings", mc.screen is VesperSettingsScreen, "screen=${scr(mc)}")
            // vanilla's Options screen keeps a singleplayer world paused; so must the hub that replaces it
            check("qa-world-settings-keeps-game-paused", mc.isPaused, "paused=${mc.isPaused} screen=${scr(mc)}") }
        act("qa-dw-options-other") { click("settings-other", 1.2) + listOf("shot qa-$tag-settings-other-world") }
        step("qa-dw-options-other-info") { mc ->
            val links = Harness.boundsIds().filter { it.startsWith("link-") }
            info("qa-world-settings-other-links", links.joinToString())
            val hidden = (mc.screen as? VesperSettingsScreen)?.let { _ -> runCatching {
                val o = OptionsScreen(VesperPauseScreen(), mc.options); o.init(mc.window.guiScaledWidth, mc.window.guiScaledHeight)
                Screens.getButtons(o).map { w -> (w.message.contents as? net.minecraft.network.chat.contents.TranslatableContents)?.key ?: w.message.string }
            }.getOrNull() } ?: emptyList()
            info("qa-world-vanilla-options-buttons", hidden.joinToString())
        }
        act("qa-dw-options-world") { if (Harness.bounds("settings-world") != null) click("settings-world", 1.2) + listOf("shot qa-$tag-settings-world") else listOf("log no world section") }
        step("qa-dw-options-world-check") { _ -> check("qa-world-settings-has-difficulty", Harness.boundsIds().any { it.contains("ifficulty") }, "ids: ${Harness.boundsIds().filter { it.contains("ifficulty") || it == "settings-world" }}") }
        act("qa-dw-options-esc") { listOf("key Escape", "sleep 2") }
        step("qa-dw-options-back") { mc -> check("qa-world-settings-back-to-pause", mc.screen is VesperPauseScreen, "screen=${scr(mc)}") }
        // Mod settings and Accounts from the pause menu: still paused, and Esc back to the pause menu
        act("qa-dw-vc") { click("pause-tile-Mod settings", 2.0) }
        step("qa-dw-vc-paused") { mc -> check("qa-world-vc-keeps-game-paused", mc.screen is VcScreen && mc.isPaused, "paused=${mc.isPaused} screen=${scr(mc)}") }
        step("qa-dw-vc-hud-open") { mc -> (mc.screen as? VcScreen)?.st?.let { it.mod = null; it.section = dev.toprak.vesper.vconfig.VcSection.HUD } }
        waitMs(1200)
        step("qa-dw-hud-editor") { mc -> dev.toprak.vesper.vconfig.VcHudScreen.openFrom(mc.screen) }
        waitMs(1800)
        act("qa-dw-hud-done") { listOf("key Escape", "sleep 2", "key Escape", "sleep 2") }
        step("qa-dw-hud-chain") { mc -> check("qa-hud-editor-done-then-esc-back-to-pause", mc.screen is VesperPauseScreen, "screen=${scr(mc)}"); if (mc.screen !is VesperPauseScreen) mc.setScreen(VesperPauseScreen()) }
        waitMs(1500)
        act("qa-dw-acc") { click("pause-tile-Accounts", 2.0) }
        step("qa-dw-acc-paused") { mc -> check("qa-world-accounts-keeps-game-paused", mc.screen is AccountsScreen && mc.isPaused, "paused=${mc.isPaused} screen=${scr(mc)}") }
        act("qa-dw-acc-esc") { listOf("key Escape", "sleep 2") }
        step("qa-dw-acc-back") { mc -> check("qa-world-accounts-back-to-pause", mc.screen is VesperPauseScreen, "screen=${scr(mc)}"); if (mc.screen !is VesperPauseScreen) mc.setScreen(VesperPauseScreen()) }
        waitMs(1500)
        // resource reload and fullscreen with the pause menu open
        step("qa-dw-reload") { mc -> mc.reloadResourcePacks() }
        waitMs(1000)
        waitFor("qa-dw-reload-done", 240_000) { it.overlay == null }
        waitMs(2000)
        step("qa-dw-reload-check") { mc -> check("qa-resource-reload-keeps-vesper-pause", mc.screen is VesperPauseScreen, "screen=${scr(mc)}") }
        shotQ("reload-pause", 300)
        act("qa-dw-fs-on") { listOf("key F11") }
        waitMs(3000)
        step("qa-dw-fs-check") { mc -> originX = 0; originY = 0; Harness.clearBounds(""); check("qa-fullscreen-keeps-vesper-pause", mc.screen is VesperPauseScreen, "screen=${scr(mc)}") }
        shotQ("fullscreen-pause", 600)
        act("qa-dw-fs-off") { listOf("key F11") }
        waitMs(3000)
        resize(bootW, bootH)
        step("qa-dw-fs-off-check") { mc -> check("qa-fullscreen-off-keeps-vesper-pause", mc.screen is VesperPauseScreen, "screen=${scr(mc)}") }
        act("qa-dw-resume") { click("pause-resume", 2.0) }
        step("qa-dw-resume-check") { mc -> if (mc.screen != null) mc.setScreen(null) }
        // death and respawn (the fixture world allows commands)
        step("qa-dw-kill") { mc -> mc.player?.connection?.sendCommand("kill") }
        waitFor("qa-dw-death", 15_000) { it.screen is DeathScreen }
        waitMs(2500)
        step("qa-dw-death-check") { mc -> check("qa-death-screen-shows", mc.screen is DeathScreen, "screen=${scr(mc)}") }
        shotQ("death", 300)
        act("qa-dw-death-esc") { listOf("key Escape", "sleep 1.5") }
        step("qa-dw-death-esc-check") { mc -> check("qa-death-screen-esc-stays", mc.screen is DeathScreen, "screen=${scr(mc)}") }
        act("qa-dw-respawn") { mc -> val sc = mc.screen ?: return@act listOf("log no screen")
            clickWidget(mc, Screens.getButtons(sc).firstOrNull { it.visible && (it.message.contents as? net.minecraft.network.chat.contents.TranslatableContents)?.key == "deathScreen.respawn" }) + listOf("sleep 3") }
        step("qa-dw-respawn-check") { mc -> check("qa-respawn-back-in-game", mc.screen == null && mc.player?.isAlive == true, "screen=${scr(mc)} alive=${mc.player?.isAlive}") }
        act("qa-dw-respawn-pause") { listOf("key Escape", "sleep 2.5") }
        step("qa-dw-respawn-pause-check") { mc -> check("qa-pause-after-respawn-is-vesper", mc.screen is VesperPauseScreen, "screen=${scr(mc)}") }
        // a double click on "Save and quit": one save, one way out, the Vesper menu
        act("qa-dw-quit-double") { (xy("pause-quit")?.let { listOf("move $it", "sleep 0.4", "click", "sleep 0.03", "click", "sleep 8") } ?: listOf("log no quit")) }
        waitFor("qa-dw-quit-done", 60_000) { it.level == null && it.screen is VesperMenuScreen }
        step("qa-dw-quit-check") { mc -> check("qa-double-click-quit-lands-on-menu", mc.level == null && mc.screen is VesperMenuScreen, "screen=${scr(mc)} level=${mc.level != null}") }
        shotQ("after-double-quit", 600)
    }

    // ------------------------------------------------------------------------------------------ performance
    private fun Suite.sample(name: String, ms: Long = 6000) {
        act("perf-$name-park") { listOf("move 3 3", "sleep 1.5") }
        step("perf-$name-start") { QaPerf.start() }
        waitMs(ms)
        step("perf-$name-stop") { mc -> info("perf-$name", QaPerf.stop() + " screen=${scr(mc)} ${mc.window.width}x${mc.window.height}") }
    }

    private fun Suite.perfPart() = with(QaTour) {
        toMenu(); sample("vesper-menu")
        step("perf-classic-title") { mc -> Vesper.openClassic(mc) }; waitMs(2000); sample("vanilla-title"); step("perf-classic-restore") { VesperConfig.mainMenu = true }
        toMenu(); open("perf-w") { mc -> VesperWorldsScreen(mc.screen) }; sample("vesper-worlds")
        step("perf-vw") { mc -> mc.setScreen(ScreenSwaps.classic(SelectWorldScreen(VesperMenuScreen()))) }; waitMs(2000); sample("vanilla-worlds")
        toMenu(); open("perf-s") { mc -> VesperServersScreen(mc.screen) }; sample("vesper-servers")
        step("perf-vs") { mc -> mc.setScreen(ScreenSwaps.classic(JoinMultiplayerScreen(VesperMenuScreen()))) }; waitMs(2000); sample("vanilla-servers")
        toMenu(); open("perf-o") { mc -> VesperSettingsScreen(mc.screen) }; sample("vesper-settings")
        step("perf-vo") { mc -> mc.setScreen(ScreenSwaps.classic(OptionsScreen(VesperMenuScreen(), mc.options))) }; waitMs(2000); sample("vanilla-options")
        toMenu(); open("perf-vc") { mc -> VcScreen(parent = mc.screen) }; sample("vesper-vc")
        step("perf-oc") { OcHooks.openClassic() }; waitMs(2500); sample("oneconfig-classic")
        toMenu()
        step("perf-join") { mc -> runCatching { mc.createWorldOpenFlows().openWorld("qa-world") { mc.setScreen(VesperMenuScreen()) } } }
        joinWait("perf")
        sample("world-hud")
        step("perf-blur-on") { VesperConfig.motionBlur = true }; sample("world-hud-motion-blur"); step("perf-blur-off") { VesperConfig.motionBlur = false }
        step("perf-pause") { mc -> mc.setScreen(VesperPauseScreen()) }; waitMs(2500); sample("vesper-pause")
        step("perf-vpause") { mc -> Vesper.openClassicPause(mc) }; waitMs(2500); sample("vanilla-pause")
        step("perf-wset") { mc -> mc.setScreen(VesperSettingsScreen(null)) }; waitMs(2500); sample("vesper-settings-world")
        step("perf-wvset") { mc -> mc.setScreen(ScreenSwaps.classic(OptionsScreen(VesperPauseScreen(), mc.options))) }; waitMs(2500); sample("vanilla-options-world")
        step("perf-close") { mc -> mc.setScreen(null) }
        leaveWorld()
    }

    // ------------------------------------------------------------------------------------------ soak (leaks)
    private fun Suite.heap(tag: String) {
        step("soak-gc-$tag") { System.gc() }
        waitMs(800)
        step("soak-heap-$tag") { mc ->
            System.gc()
            val used = ManagementFactory.getMemoryMXBean().heapMemoryUsage.used / 1048576.0
            val threads = Thread.getAllStackTraces().keys
            val vt = threads.filter { it.name.contains("Vesper", true) }
            QaPerf.heap += used; QaPerf.threads += threads.size
            info("soak-heap", String.format(Locale.ROOT, "%s used=%.1fMB threads=%d vesper=%d (%s) screen=%s", tag, used, threads.size, vt.size,
                vt.groupingBy { it.name }.eachCount().entries.joinToString { "${it.key}x${it.value}" }, scr(mc)))
        }
    }

    private fun Suite.soakPart(minutes: Int) = with(QaTour) {
        // one cycle ~16 s: every Vesper page on the title side, then the same with the world open
        val cycles = (minutes * 60 / 2 / 16).coerceAtLeast(2)
        toMenu(); heap("start")
        for (i in 1..cycles) {
            open("sk-w$i") { mc -> ScreenSwaps.worlds(mc.screen) }
            open("sk-s$i") { mc -> ScreenSwaps.servers(VesperMenuScreen()) }
            open("sk-o$i") { mc -> ScreenSwaps.settings(VesperMenuScreen()) }
            open("sk-v$i") { mc -> VcScreen(parent = VesperMenuScreen()) }
            open("sk-a$i") { mc -> AccountsScreen(VesperMenuScreen()) }
            toMenu()
            if (i % 4 == 0 || i == cycles) heap("title-$i")
        }
        step("sk-join") { mc -> runCatching { mc.createWorldOpenFlows().openWorld("qa-world") { mc.setScreen(VesperMenuScreen()) } } }
        joinWait("soak")
        heap("world-start")
        for (i in 1..cycles) {
            act("sk-p$i") { listOf("key Escape", "sleep 1.6", "key Escape", "sleep 1.2") }
            step("sk-wo$i") { mc -> mc.setScreen(VesperSettingsScreen(VesperPauseScreen())) }; waitMs(1500)
            step("sk-wv$i") { mc -> mc.setScreen(VcScreen(parent = null)) }; waitMs(1500)
            step("sk-wc$i") { mc -> mc.setScreen(null) }; waitMs(1200)
            act("sk-inv$i") { listOf("key e", "sleep 1", "key Escape", "sleep 0.8") }
            if (i % 4 == 0 || i == cycles) heap("world-$i")
        }
        step("soak-verdict") { _ ->
            val h = QaPerf.heap; val t = QaPerf.threads
            info("soak-summary", "heap MB ${h.joinToString { String.format(Locale.ROOT, "%.0f", it) }} threads ${t.joinToString()}")
            if (h.size >= 4) {
                // compare the second sample of each half (first is warm-up) with the last one of that half
                val growth = h.last() - h[h.size / 2]
                check("soak-heap-no-runaway-growth", growth < 96.0, String.format(Locale.ROOT, "world half grew %.1f MB", growth))
            }
            check("soak-threads-bounded", (t.maxOrNull() ?: 0) - (t.firstOrNull() ?: 0) < 40, "threads ${t.firstOrNull()} -> max ${t.maxOrNull()}")
        }
        leaveWorld()
    }

    // ------------------------------------------------------------------------------------------ persistence
    private val persistFile get() = File(Minecraft.getInstance().gameDirectory, "qa-persist.txt")

    private fun Suite.persistSet() = with(QaTour) {
        toMenu()
        open("ps-settings") { mc -> ScreenSwaps.settings(mc.screen) }
        val before = HashMap<String, String>()
        step("ps-before") { mc -> before["parallax"] = VesperConfig.parallax.toString(); before["strength"] = VesperConfig.motionBlurStrength.toString(); before["fov"] = mc.options.fov().get().toString() }
        act("ps-vesper") { click("settings-vesper", 1.0) }
        act("ps-parallax") { click("toggle-Panorama parallax", 0.8) }
        act("ps-motion") { click("settings-motion", 1.0) }
        act("ps-strength") { r("slider-Strength")?.let { b -> val y = b.center.y.toInt() + originY
            listOf("drag ${(b.left + b.width * 0.5f).toInt() + originX} $y ${(b.left + b.width * 0.85f).toInt() + originX} $y 12", "sleep 0.8") } ?: listOf("log no strength slider") }
        act("ps-video") { click("settings-video", 1.0) }
        act("ps-fov") { r("slider-FOV")?.let { b -> val y = b.center.y.toInt() + originY
            listOf("drag ${(b.left + b.width * 0.5f).toInt() + originX} $y ${(b.left + b.width * 0.75f).toInt() + originX} $y 12", "sleep 0.8") } ?: listOf("log no FOV slider") }
        act("ps-close") { listOf("key Escape", "sleep 2") }
        step("ps-write") { mc ->
            val now = mapOf("parallax" to VesperConfig.parallax.toString(), "strength" to VesperConfig.motionBlurStrength.toString(), "fov" to mc.options.fov().get().toString())
            for ((k, v) in now) check("persist-set-$k-changed", v != before[k], "${before[k]} -> $v")
            persistFile.writeText(now.entries.joinToString("\n") { "${it.key}=${it.value}" } + "\n")
        }
    }

    private fun Suite.persistVerify() {
        step("pv-check") { mc ->
            val f = persistFile
            if (!f.exists()) { fail("persist-verify", "no ${f.name} from the first run"); return@step }
            val want = f.readLines().filter { '=' in it }.associate { it.substringBefore('=') to it.substringAfter('=') }
            val now = mapOf("parallax" to VesperConfig.parallax.toString(), "strength" to VesperConfig.motionBlurStrength.toString(), "fov" to mc.options.fov().get().toString())
            for ((k, v) in want) check("persist-after-restart-$k", now[k] == v, "saved $v, after restart ${now[k]}")
        }
    }
}

/** Frame interval (any frame: screen frames and in-world HUD frames) and screen render cost, sampled on demand. */
internal object QaPerf {
    private val intervals = ArrayList<Double>()
    private val renders = ArrayList<Double>()
    private var last = 0L
    private var renderStart = 0L
    @Volatile private var on = false
    private var inited = false
    val heap = ArrayList<Double>()
    val threads = ArrayList<Int>()

    fun init() {
        if (inited) return
        inited = true
        ScreenEvents.AFTER_INIT.register { _, screen, _, _ ->
            ScreenEvents.beforeRender(screen).register { _, _, _, _, _ -> renderStart = System.nanoTime() }
            ScreenEvents.afterRender(screen).register { _, _, _, _, _ ->
                val now = System.nanoTime()
                if (on && renderStart != 0L) renders += (now - renderStart) / 1e6
                mark(now)
            }
        }
        HudElementRegistry.addLast(Identifier.fromNamespaceAndPath("vesper", "qa_frame")) { _, _ -> if (Minecraft.getInstance().screen == null) mark(System.nanoTime()) }
    }

    private fun mark(now: Long) {
        if (on && last != 0L) { val d = (now - last) / 1e6; if (d > 0.2) intervals += d else return }
        last = now
    }

    fun start() { intervals.clear(); renders.clear(); last = 0L; on = true }

    fun stop(): String {
        on = false
        fun pct(xs: List<Double>, p: Double) = if (xs.isEmpty()) Double.NaN else xs.sorted()[((xs.size - 1) * p).toInt()]
        val avg = intervals.average()
        return String.format(Locale.ROOT, "frames=%d interval avg=%.2f p95=%.2f fps=%.1f screen_render avg=%.3f p95=%.3f",
            intervals.size, avg, pct(intervals, 0.95), 1000.0 / avg, if (renders.isEmpty()) Double.NaN else renders.average(), pct(renders, 0.95))
    }
}
