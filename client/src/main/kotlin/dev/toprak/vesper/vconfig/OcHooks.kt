package dev.toprak.vesper.vconfig

import dev.toprak.vesper.Vesper
import dev.toprak.vesper.VesperConfig
import net.fabricmc.fabric.api.client.event.lifecycle.v1.ClientLifecycleEvents
import net.minecraft.client.Minecraft

/**
 * Right Shift -> VesperConfig, without a mixin.
 *
 * OneConfig's "open OneConfig" keybind (default Right Shift, rebindable in its preferences) is a plain
 * `OneConfigKeybind` whose action OneConfig installs through the public static `OneConfigConfig.setOpenAction`
 * (its source: "the open action comes from the minecraft module via setOpenAction since it cannot be
 * serialized"). Vesper calls the same setter once every mod has initialised, so the very same key (the player's
 * own binding, OneConfig's conflict detection, its input capture while typing) opens VesperConfig, and
 * OneConfig's screen is no longer opened by it. Nothing is patched. OneConfig's screen stays reachable:
 * "Classic OneConfig" in VesperConfig, `/oneconfig`, and its public `OneConfigUI.open()`. Turning the setting
 * "Right Shift opens VesperConfig" off puts OneConfig's own action back unchanged ([restoreClassic]).
 */
object OcHooks {
    @Volatile var installed = false
        private set
    /** OneConfig's own action, kept so it can be handed back exactly. */
    private var original: Function1<Boolean, Boolean>? = null

    /**
     * OneConfig's first-launch toast says "Press Right Shift to open OneConfig", which is wrong once the key opens
     * VesperConfig (and it sat over the play card). It is retired here and the menu shows Vesper's own hint once.
     */
    @Volatile var firstLaunchHint = false

    private fun retireOneConfigWelcome() {
        runCatching {
            val shown = runCatching {
                org.polyfrost.oneconfig.internal.OneConfig::class.java.getDeclaredField("firstLaunchToast").apply { isAccessible = true }.get(null) != null
            }.getOrDefault(false)
            if (org.polyfrost.oneconfig.internal.OneConfigConfig.showFirstLaunchMessage || shown) {
                org.polyfrost.oneconfig.internal.OneConfigConfig.markFirstLaunchShown()
                if (shown) org.polyfrost.oneconfig.internal.OneConfig.dismissFirstLaunchToast()
                firstLaunchHint = true
            }
        }.onFailure { Vesper.log.debug("VesperConfig: OneConfig's welcome toast left alone ({})", it.toString()) }
    }

    /** The menu key's name as the player has it bound ("Right Shift" unless changed). */
    fun keyName(): String = runCatching { org.polyfrost.oneconfig.internal.OneConfigConfig.oneConfigKeybind.displayName() }.getOrNull()?.ifBlank { null } ?: "Right Shift"

    fun init() {
        // CLIENT_STARTED runs after every client entrypoint (OneConfig's included), so mod order doesn't matter
        ClientLifecycleEvents.CLIENT_STARTED.register { apply() }
    }

    fun apply() {
        if (!VesperConfig.replaceOneConfigKey) { restoreClassic(); return }
        if (installed) return
        runCatching {
            val cls = org.polyfrost.oneconfig.internal.OneConfigConfig::class.java
            if (original == null) original = runCatching {
                @Suppress("UNCHECKED_CAST")
                cls.getDeclaredField("openAction").apply { isAccessible = true }.get(null) as Function1<Boolean, Boolean>?
            }.getOrNull()
            org.polyfrost.oneconfig.internal.OneConfigConfig.setOpenAction { pressed -> onKey(pressed) }
            installed = true
            retireOneConfigWelcome()
            Vesper.log.info("VesperConfig: OneConfig's menu key ({}) now opens VesperConfig",
                runCatching { org.polyfrost.oneconfig.internal.OneConfigConfig.oneConfigKeybind.displayName() }.getOrDefault("?"))
        }.onFailure {
            installed = false
            Vesper.log.warn("VesperConfig: couldn't take over OneConfig's menu key; it keeps opening OneConfig ({})", it.toString())
        }
    }

    /** Gives the key back to OneConfig (its own captured action, or an equivalent). */
    fun restoreClassic() {
        if (!installed) return
        runCatching {
            val o = original
            org.polyfrost.oneconfig.internal.OneConfigConfig.setOpenAction(o ?: { pressed ->
                if (pressed && Minecraft.getInstance().screen == null) Minecraft.getInstance().schedule { openClassic() }
                true
            })
            installed = false
            Vesper.log.info("VesperConfig: OneConfig's menu key opens OneConfig again")
        }
    }

    /** Toggle like OneConfig: open from the game; close VesperConfig if it is the screen on top. */
    private fun onKey(pressed: Boolean): Boolean {
        if (!pressed) return true
        val mc = Minecraft.getInstance()
        mc.schedule {
            val s = mc.screen
            when {
                s is VcScreen -> if (!s.capturingKeys) s.closeNow()
                s == null -> VcScreen.openNow()
                // Vesper's own menus have no text field: the key works there too, and closing comes back to them
                s is dev.toprak.vesper.ui.VesperMenuScreen -> { s.navigating = true; VcScreen.openNow(parent = s) }
                s is dev.toprak.vesper.ui.VesperPauseScreen -> { s.navigatingAway(); VcScreen.openNow(parent = s) }
                else -> {} // another screen (chat, inventory, a text field, a mod's menu) has the keyboard
            }
        }
        return true
    }

    /** OneConfig's own screen: its public UI API, or opened on one config through its screen class. */
    fun openClassic(configId: String? = null) {
        val mc = Minecraft.getInstance()
        runCatching {
            if (configId != null) mc.setScreen(org.polyfrost.oneconfig.internal.ui.compose.impls.OneConfigUIScreen(configId))
            else org.polyfrost.oneconfig.api.ui.v1.OneConfigUI.open()
        }.onFailure {
            Vesper.log.warn("VesperConfig: couldn't open OneConfig's own screen", it)
            runCatching { mc.setScreen(org.polyfrost.oneconfig.internal.ui.compose.impls.OneConfigUIScreen()) }
        }
    }

    /** OneConfig's own HUD editor. */
    fun openClassicHudEditor() {
        runCatching { org.polyfrost.oneconfig.api.hud.v1.HudManager.openEditor() }
            .onFailure { Vesper.log.warn("VesperConfig: OneConfig's HUD editor didn't open", it) }
    }
}
