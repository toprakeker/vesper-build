package dev.toprak.vesper

import net.fabricmc.loader.api.FabricLoader

/**
 * Poly+ (polyplus) can replace the title screen with its own menu. Vesper never fights it: when Poly+ is
 * loaded and says its menu replaces the title screen, Vesper leaves the title screen alone (defers).
 *
 * Detection asks Poly+ itself through its public static `MainMenuReplacement.replacesTitleScreen()` (read-only,
 * no mixin, no patching). If that call is unavailable in a future Poly+ version we assume Poly+ does replace it,
 * so the failure mode is "Vesper steps aside", never "two menus fight over setScreen".
 * The pause screen works the same way with Poly+'s pause style (anything but VANILLA = Poly+ owns it).
 */
object PolyPlusCompat {
    val loaded: Boolean by lazy { FabricLoader.getInstance().isModLoaded("polyplus") }

    private val probe: (() -> Boolean)? by lazy {
        if (!loaded) return@lazy null
        runCatching<() -> Boolean> {
            val m = Class.forName("org.polyfrost.polyplus.client.gui.MainMenuReplacement").getMethod("replacesTitleScreen")
            return@runCatching { m.invoke(null) as Boolean }
        }.onFailure { Vesper.log.warn("Poly+ is loaded but its menu state can't be read; assuming its menu is on", it) }
            .getOrNull()
    }

    /** True when Poly+ will (or may) put its own menu in place of the title screen. */
    fun menuActive(): Boolean {
        if (!loaded) return false
        val p = probe ?: return true
        return runCatching { p() }.getOrDefault(true)
    }

    fun shouldDefer(): Boolean = VesperConfig.deferToPolyPlus && menuActive()

    /** Poly+'s pause style (its public `PolyPlusPauseConfig.getPauseScreenStyle()`, an enum), read by reflection. */
    private val pauseProbe: (() -> String)? by lazy {
        if (!loaded) return@lazy null
        runCatching<() -> String> {
            val m = Class.forName("org.polyfrost.polyplus.client.PolyPlusPauseConfig").getMethod("getPauseScreenStyle")
            return@runCatching { (m.invoke(null) as Enum<*>).name }
        }.onFailure { Vesper.log.warn("Poly+ is loaded but its pause style can't be read; assuming its own pause screen is on", it) }
            .getOrNull()
    }

    /** True when Poly+ draws its own (non-vanilla) pause screen, or may: then the Game Menu is left to Poly+. */
    fun pauseActive(): Boolean {
        if (!loaded) return false
        val p = pauseProbe ?: return true
        return runCatching { p() != "VANILLA" }.getOrDefault(true)
    }

    fun shouldDeferPause(): Boolean = VesperConfig.deferToPolyPlus && pauseActive()
}
