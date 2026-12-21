package dev.toprak.vesper.dev

import dev.toprak.vesper.MenuGuard
import dev.toprak.vesper.VesperConfig
import dev.toprak.vesper.ui.VesperMenuScreen
import dev.toprak.vesper.ui.settings.VesperSettingsScreen
import net.fabricmc.fabric.api.client.screen.v1.Screens
import net.minecraft.client.Minecraft
import net.minecraft.client.gui.screens.TitleScreen
import net.minecraft.client.gui.screens.options.OptionsScreen
import net.minecraft.client.multiplayer.ClientLevel

/**
 * "Always use Vesper main menu" against the synthetic test mod MenuHog (client/testmods/menuhog, never shipped):
 * PART=menuguard on tools/suite-remote.sh with ADDJAR=<menuhog jar> and JVMX=-Dmenuhog.mode=<start-up mode 0..4>.
 * Start-up in that mode, then for every mode 1-4: back to the title screen, a world left, a page opened by a real click;
 * the setting OFF gives MenuHog its menu back; "Other menu" reaches it and its own buttons work; a ping-pong MenuHog
 * stops the guard after 3 take-overs. Mode 0 = control run (no take-over may happen with the real mod set).
 */
internal object MenuGuardTest {
    private val bootMode = Integer.getInteger("menuhog.mode", 0)
    private fun hog(mc: Minecraft) = mc.screen?.javaClass?.name?.endsWith("HogMenu") == true
    private fun setMode(m: Int) = System.setProperty("menuhog.mode", m.toString())
    private fun hogField(name: String, v: Boolean) = runCatching {
        Class.forName("dev.toprak.menuhog.MenuHog").getField(name).setBoolean(null, v)
    }

    /** A real click on a vanilla button of the current screen, by its label. */
    private fun clickButton(mc: Minecraft, label: String): List<String> {
        val s = mc.screen ?: return listOf("log no screen")
        val b = Screens.getButtons(s).firstOrNull { it.message.string == label } ?: return listOf("log missing button $label")
        val k = mc.window.guiScale
        val x = ((b.x + b.width / 2) * k).toInt() + Suite.originX
        val y = ((b.y + b.height / 2) * k).toInt() + Suite.originY
        return listOf("move $x $y", "sleep 0.4", "click", "sleep 2.5")
    }

    fun plan(s: Suite) = with(s) {
        step("boot", 600_000, { it.overlay == null && it.screen != null }) {}
        waitMs(6000)
        step("mg-boot") { mc ->
            info("mg-boot-mode", "$bootMode screen=${mc.screen?.javaClass?.name} ${MenuGuard.debugState()}")
            check("mg-boot-vesper-menu", mc.screen is VesperMenuScreen, "screen=${mc.screen?.javaClass?.name}")
            if (bootMode == 0) check("mg-boot-no-takeover", MenuGuard.other == null, "other=${MenuGuard.other?.javaClass?.name}")
            else check("mg-boot-took-over", MenuGuard.other?.javaClass?.name?.endsWith("HogMenu") == true, "other=${MenuGuard.other?.javaClass?.name}")
        }
        shot("mg-boot-m$bootMode", 600)
        if (bootMode != 0) {
            // "Other menu" reaches the replaced screen, it stays, and its own buttons open their screens
            act("mg-other") { click("icon-Other menu", 3.0) + listOf("shot mg-other-menu") }
            step("mg-other-check") { mc -> check("mg-other-opens-hog", hog(mc), "screen=${scr(mc)}") }
            act("mg-hog-options") { mc -> clickButton(mc, "Hog Options") + listOf("shot mg-hog-options") }
            step("mg-hog-options-check") { mc -> check("mg-hog-options-reachable", mc.screen is VesperSettingsScreen || mc.screen is OptionsScreen, "screen=${scr(mc)}") }
            act("mg-hog-options-back") { listOf("key Escape", "sleep 2.5") }
            step("mg-hog-back-check") { mc -> check("mg-hog-back-stays", hog(mc), "screen=${scr(mc)}") }
        }
        // -Dvesper.mg.short=true: start-up checks only (one run per start-up mode)
        if (System.getProperty("vesper.mg.short") == "true") { quit(); return@with }
        var worldMade = false
        for (m in 1..4) {
            step("mg-m$m-title") { mc -> if (mc.screen !is VesperMenuScreen) mc.setScreen(VesperMenuScreen()); setMode(m); mc.setScreen(TitleScreen()) }
            waitMs(3000)
            step("mg-m$m-title-check") { mc -> check("mg-m$m-title-vesper", mc.screen is VesperMenuScreen, "screen=${scr(mc)} ${MenuGuard.debugState()}") }
            shot("mg-m$m-title", 400)
            // a page opened from the menu by a real click is the player's: it stays
            act("mg-m$m-settings") { click("nav-Settings", 3.0) }
            step("mg-m$m-settings-check") { mc -> check("mg-m$m-settings-stays", mc.screen is VesperSettingsScreen, "screen=${scr(mc)}") }
            act("mg-m$m-settings-back") { click("page-back", 2.5) }
            step("mg-m$m-back-check") { mc -> check("mg-m$m-page-back-vesper", mc.screen is VesperMenuScreen, "screen=${scr(mc)}") }
            // a world left: the game wants the main menu again
            if (!worldMade) {
                worldMade = true
                step("mg-world") { mc ->
                    val cfg = net.minecraft.world.level.WorldDataConfiguration.DEFAULT
                    val ls = net.minecraft.world.level.LevelSettings("mg", net.minecraft.world.level.GameType.CREATIVE, false, net.minecraft.world.Difficulty.PEACEFUL, true,
                        net.minecraft.world.level.gamerules.GameRules(cfg.enabledFeatures()), cfg)
                    mc.createWorldOpenFlows().createFreshLevel("mg", ls, net.minecraft.world.level.levelgen.WorldOptions(20261221L, false, false),
                        { net.minecraft.world.level.levelgen.presets.WorldPresets.createFlatWorldDimensions(it) }, mc.screen ?: TitleScreen())
                }
            } else step("mg-m$m-join") { mc -> mc.createWorldOpenFlows().openWorld("mg") { mc.setScreen(VesperMenuScreen()) } }
            joinWait("mg-m$m")
            step("mg-m$m-leave") { mc -> mc.disconnectFromWorld(ClientLevel.DEFAULT_QUIT_MESSAGE) }
            waitMs(5000)
            step("mg-m$m-leave-check") { mc -> check("mg-m$m-leave-vesper", mc.screen is VesperMenuScreen, "screen=${scr(mc)} ${MenuGuard.debugState()}") }
            shot("mg-m$m-leave", 400)
        }
        // setting OFF: the other mod's menu is back, in every mode
        for (m in 1..4) {
            step("mg-off-m$m") { mc -> VesperConfig.alwaysVesperMenu = false; setMode(m); mc.setScreen(TitleScreen()) }
            waitMs(3000)
            step("mg-off-m$m-check") { mc -> check("mg-off-m$m-hog-menu", hog(mc), "screen=${scr(mc)}") }
            shot("mg-off-m$m", 400)
            step("mg-off-m$m-restore") { mc -> VesperConfig.alwaysVesperMenu = true; setMode(0); mc.setScreen(TitleScreen()) }
            waitMs(2000)
        }
        step("mg-restored-check") { mc -> check("mg-on-again-vesper", mc.screen is VesperMenuScreen, "screen=${scr(mc)}") }
        // a mod that fights back every tick: the guard gives up after 3 take-overs (no endless swap)
        step("mg-pingpong") { mc -> setMode(4); hogField("userLeft", false); System.setProperty("menuhog.pingpong", "true"); mc.setScreen(TitleScreen()) }
        waitMs(6000)
        step("mg-pingpong-check") { mc ->
            info("mg-pingpong-state", "screen=${scr(mc)} ${MenuGuard.debugState()}")
            check("mg-pingpong-guard-stopped", MenuGuard.debugState().contains("stopped=true"))
            check("mg-pingpong-settled", hog(mc), "screen=${scr(mc)}")
            System.setProperty("menuhog.pingpong", "false"); setMode(0)
        }
        shot("mg-pingpong", 400)
        quit()
    }
}
