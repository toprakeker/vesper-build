@file:OptIn(org.polyfrost.oneconfig.api.ui.v1.ExperimentalOneConfigUiApi::class)

package dev.toprak.vesper.vconfig

import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import com.mojang.blaze3d.platform.InputConstants
import dev.toprak.vesper.Vesper
import dev.toprak.vesper.ui.VesperOptions
import net.minecraft.client.KeyMapping
import net.minecraft.client.Minecraft
import net.minecraft.client.gui.GuiGraphics
import net.minecraft.client.input.KeyEvent
import net.minecraft.client.input.MouseButtonEvent
import org.polyfrost.compose.minecraft.screen.ComposeScreen
import org.polyfrost.oneconfig.api.config.v1.Property
import org.polyfrost.oneconfig.api.config.v1.Tree
import org.polyfrost.oneconfig.api.ui.v1.keybind.KeyModifiers
import org.polyfrost.oneconfig.api.ui.v1.keybind.KeybindManager
import org.polyfrost.oneconfig.api.ui.v1.keybind.OneConfigKeybind
import org.lwjgl.glfw.GLFW
import java.util.function.BooleanSupplier

enum class VcSection(val label: String) { MODS("Mods"), HUD("HUD"), KEYBINDS("Keybinds"), PROFILES("Profiles"), ACCOUNTS("Accounts"), VESPER("Vesper") }

/** A key/mouse recording in progress: [apply] gets (keys, mouse buttons, OneConfig modifier mask). */
class Recording(val target: Any, val apply: (IntArray?, IntArray?, Byte) -> Unit)

/** All of VesperConfig's UI state (Compose snapshot state, so the UI follows it). */
class VcState {
    var section by mutableStateOf(VcSection.MODS)
    var mod by mutableStateOf<ModEntry?>(null)
    /** Sub-pages opened inside the current mod (OneConfig "submenu" trees). */
    val path = mutableStateListOf<Tree>()
    var tab by mutableIntStateOf(0)
    var revision by mutableIntStateOf(0)
    var query by mutableStateOf("")
    var category by mutableStateOf("All")
    var recording by mutableStateOf<Recording?>(null)
    var typing by mutableStateOf(false)
    var highlight by mutableStateOf<Property<*>?>(null)
    var mods by mutableStateOf<List<ModEntry>>(emptyList())
    var toast by mutableStateOf<String?>(null)
    var toastAt = 0L

    fun reloadMods() { mods = runCatching { Mods.list() }.getOrElse { Vesper.log.warn("VesperConfig: mod list failed", it); emptyList() } }

    fun openMod(e: ModEntry, highlight: Property<*>? = null) {
        if (e.kind == ModEntry.Kind.SCREEN || e.tree == null && e.kind != ModEntry.Kind.HUD) { e.open?.invoke(); return }
        if (e.kind == ModEntry.Kind.HUD) { section = VcSection.HUD; return }
        mod = e; path.clear(); tab = 0; this.highlight = highlight
    }

    fun push(t: Tree) { path.add(t); tab = 0 }

    fun write(p: Property<*>, v: Any?, root: Tree, live: Boolean = false) {
        if (Oc.set(p, v)) { Oc.markDirty(root); if (!live) revision++ }
        else say("Couldn't change “${Oc.title(p)}”")
    }

    fun choose(p: Property<*>, i: Int, root: Tree) { Oc.choose(p, i); Oc.markDirty(root); revision++ }

    fun recordProperty(p: Property<*>, root: Tree) {
        recording = Recording(p) { keys, mouse, mods -> writeKeybind(p, keys, mouse, mods, root) }
    }

    /** Same write path as OneConfig's own keybind editor: copy (keeps the subtype), set, then re-register. */
    @Suppress("UNCHECKED_CAST")
    fun writeKeybind(p: Property<*>, keys: IntArray?, mouse: IntArray?, mods: Byte, root: Tree) {
        runCatching {
            val old = p.get() as? OneConfigKeybind
            val nk = old?.copyWith(keys, mouse, mods) ?: OneConfigKeybind(keys, mouse, mods, 0L) { true }
            (p as Property<Any>).set(nk)
            val applied = p.get() as? OneConfigKeybind ?: nk
            applied.keyCodes = keys; applied.mouseBtns = mouse; applied.mods = mods
            KeybindManager.replace(old, applied)
            Oc.markDirty(root)
        }.onFailure { Vesper.log.warn("VesperConfig: couldn't rebind {}", p.id, it); say("Couldn't rebind “${Oc.title(p)}”") }
        revision++
    }

    fun recordVanilla(k: KeyMapping) {
        recording = Recording(k) { keys, mouse, _ ->
            val mc = Minecraft.getInstance()
            val key = when {
                mouse != null && mouse.isNotEmpty() -> InputConstants.Type.MOUSE.getOrCreate(mouse[0])
                keys != null && keys.isNotEmpty() -> InputConstants.Type.KEYSYM.getOrCreate(keys[0])
                else -> InputConstants.UNKNOWN
            }
            k.setKey(key)
            KeyMapping.resetMapping()
            mc.options.save()
            revision++
        }
    }

    fun say(text: String) { toast = text; toastAt = System.currentTimeMillis() }

    /** Other keybind options (any mod, OneConfig itself, HUD elements) bound to the same keys as [kb]. */
    fun keybindConflicts(p: Property<*>, kb: OneConfigKeybind): List<Property<*>> =
        Oc.keybinds(revision) { keybindTrees() }.filter { (q, other) -> q !== p && kb.conflictsWith(other) }.map { it.first }

    fun keybindTrees(): List<Tree> {
        val out = ArrayList<Tree>()
        runCatching {
            listOf(org.polyfrost.oneconfig.api.config.v1.ConfigManager.core(), org.polyfrost.oneconfig.api.config.v1.ConfigManager.internal(),
                org.polyfrost.oneconfig.api.config.v1.ConfigManager.active()).flatMap { it.trees() }.firstOrNull { it.id == "oneconfig.json" }
        }.getOrNull()?.let(out::add)
        mods.mapNotNullTo(out) { it.tree }
        Huds.all().mapNotNullTo(out) { it.tree }
        return out.distinct()
    }
}

/**
 * VesperConfig: Vesper's own settings screen, a frontend over OneConfig's config data (see [Oc]). Opened by
 * OneConfig's menu key (Right Shift by default, see [OcHooks]), from the Vesper menus and from `/vesper`.
 */
class VcScreen(
    initial: VcSection = VcSection.MODS,
    internal val parent: net.minecraft.client.gui.screens.Screen? = null,
    state: VcState? = null,
) : ComposeScreen(RenderMode.ON_DEMAND, VesperOptions) {
    val st = state ?: VcState().apply { section = initial }
    private var sizedAt: Pair<Int, Int>? = null
    internal var appear by mutableFloatStateOf(0f)

    /** True while a text field or the key recorder has the keyboard (the menu key must not close the screen). */
    val capturingKeys: Boolean get() = st.recording != null || st.typing

    private val capture = BooleanSupplier { Minecraft.getInstance().screen === this && capturingKeys }
    private var heldMods: Byte = 0
    private var pendingModifierKey = -1

    @Composable
    override fun compose() {
        VcRoot(this, st)
    }

    override fun init() {
        super.init()
        sizedAt = client.window.width to client.window.height
        if (st.mods.isEmpty()) st.reloadMods()
        runCatching { KeybindManager.addInputCapture(capture) }
        VcHarness.screenOpened(this)
    }

    override fun removed() {
        super.removed()
        runCatching { KeybindManager.removeInputCapture(capture) }
        st.recording = null
        Oc.flush()
        OcHooks.apply()
    }

    /** Pauses singleplayer like OneConfig's own screen (0.5.3 let the world run on behind "Mod settings"). */
    override fun isPauseScreen(): Boolean = true

    /**
     * Resized while open (window drag, a GUI-scale step): the panel kept a stale size, 430 x 224 px in an 854 x 480
     * window with the page title broken into single letters (QA 2026-12-20); the numbers fit constraints taken at the
     * old density and drawn at the new one. PolyCompose resizes the scene without calling init(), and a fresh screen
     * lays out right, so a size change hands over to a new screen with the same state (page, mod, search).
     */
    override fun resize(width: Int, height: Int) {
        super.resize(width, height)
        val size = client.window.width to client.window.height
        if (sizedAt != null && sizedAt != size && st.recording == null) {
            sizedAt = size
            client.schedule { if (client.screen === this) client.setScreen(VcScreen(st.section, parent, st)) }
        }
    }

    override fun blurAlpha(): Float = (if (client.level != null) 1f else 0.6f) * appear.coerceIn(0f, 1f)

    override fun densityScale(): Float = dev.toprak.vesper.ui.VesperDensity.of(client, 0.85f)

    override val drawsControllerFocusRing: Boolean get() = false

    // ------------------------------------------------------------------------------------------ key recording

    override fun keyPressed(event: KeyEvent): Boolean {
        val rec = st.recording
        if (rec != null) {
            val key = event.key()
            when {
                key == GLFW.GLFW_KEY_ESCAPE -> st.recording = null
                key == GLFW.GLFW_KEY_BACKSPACE || key == GLFW.GLFW_KEY_DELETE -> finish(rec, null, null, KeyModifiers.NONE)
                KeyModifiers.of(key) != KeyModifiers.NONE -> {
                    heldMods = (heldMods.toInt() or KeyModifiers.of(key).toInt()).toByte(); pendingModifierKey = key
                }
                else -> finish(rec, intArrayOf(key), null, heldMods)
            }
            return true
        }
        return super.keyPressed(event)
    }

    override fun keyReleased(event: KeyEvent): Boolean {
        val rec = st.recording
        if (rec != null) {
            val key = event.key()
            if (key == pendingModifierKey) {
                // a modifier pressed and released on its own is the binding (e.g. Right Shift)
                finish(rec, intArrayOf(key), null, KeyModifiers.NONE)
            }
            return true
        }
        return super.keyReleased(event)
    }

    override fun mouseClicked(event: MouseButtonEvent, doubleClick: Boolean): Boolean {
        val rec = st.recording
        if (rec != null) {
            val b = event.button()
            if (b == GLFW.GLFW_MOUSE_BUTTON_LEFT) st.recording = null // a click elsewhere cancels
            else finish(rec, null, intArrayOf(b), heldMods)
            return true
        }
        return super.mouseClicked(event, doubleClick)
    }

    private fun finish(rec: Recording, keys: IntArray?, mouse: IntArray?, mods: Byte) {
        st.recording = null; heldMods = 0; pendingModifierKey = -1
        runCatching { rec.apply(keys, mouse, mods) }.onFailure { Vesper.log.warn("VesperConfig: keybind write failed", it) }
    }

    override fun onClose() {
        if (st.recording != null) { st.recording = null; return }
        if (st.mod != null) {
            if (st.path.isNotEmpty()) st.path.removeAt(st.path.lastIndex) else { st.mod = null; st.highlight = null }
            return
        }
        leave()
    }

    /** Closes for real (Esc on the top level, the close button, the menu key). */
    fun closeNow() { st.mod = null; st.recording = null; leave() }

    /** Back to the screen it was opened from (the settings hub, the Vesper menu, the pause menu), else the game. */
    private fun leave() { if (parent != null) client.setScreen(parent) else super.onClose() }

    override fun renderBackground(g: GuiGraphics, mouseX: Int, mouseY: Int, delta: Float) {
        super.renderBackground(g, mouseX, mouseY, delta)
    }

    companion object {
        fun open(section: VcSection = VcSection.MODS, parent: net.minecraft.client.gui.screens.Screen? = null) {
            val mc = Minecraft.getInstance()
            // never inside a Compose/input dispatch: after the current frame
            mc.schedule { openNow(section, parent) }
        }

        fun openNow(section: VcSection = VcSection.MODS, parent: net.minecraft.client.gui.screens.Screen? = null) {
            val mc = Minecraft.getInstance()
            runCatching { mc.setScreen(VcScreen(section, parent)) }.onFailure {
                Vesper.log.error("VesperConfig failed to open; opening OneConfig instead", it)
                OcHooks.openClassic()
            }
        }
    }
}
