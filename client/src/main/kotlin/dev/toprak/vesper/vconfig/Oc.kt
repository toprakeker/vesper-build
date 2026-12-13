package dev.toprak.vesper.vconfig

import dev.toprak.vesper.Vesper
import net.minecraft.locale.Language
import net.minecraft.network.chat.Component
import org.polyfrost.oneconfig.api.config.v1.Config
import org.polyfrost.oneconfig.api.config.v1.ConfigManager
import org.polyfrost.oneconfig.api.config.v1.Node
import org.polyfrost.oneconfig.api.config.v1.Property
import org.polyfrost.oneconfig.api.config.v1.Tree
import java.lang.reflect.Array as RArray

/**
 * VesperConfig's read/write layer over OneConfig's config data model (OneConfig 1.11, LGPL-3.0 + Polyfrost's
 * additional terms). Nothing of OneConfig's UI is used or copied: the trees, properties and their metadata are
 * read through OneConfig's own API and rendered by Vesper's components. Writes go through `Property.set` (so the
 * mod's callbacks and OneConfig's listeners run) and are saved with `ConfigManager.save`.
 *
 * Grouping follows OneConfig's data conventions: a property's "category"/"subcategory" metadata picks its page
 * tab and section; a nested Tree is an accordion (or a sub-page when it carries "submenu"), headed by its
 * "enableToggle" or "primary" property.
 */
object Oc {
    const val DEFAULT_GROUP = "General"

    /** The kinds of option VesperConfig draws itself; [OTHER] gets a summary row with "Edit in OneConfig". */
    enum class Kind { SWITCH, CHECKBOX, SLIDER, NUMBER, TEXT, DROPDOWN, RADIO, MULTI, COLOR, KEYBIND, BUTTON, INFO, RANGE, OTHER }

    fun kindOf(p: Property<*>): Kind {
        val v = p.getMetadata<Any?>("visualizer") ?: return Kind.OTHER
        val name = (v as? Class<*>)?.simpleName ?: v.javaClass.simpleName
        return when (name) {
            "SwitchVisualizer" -> Kind.SWITCH
            "CheckboxVisualizer" -> Kind.CHECKBOX
            "SliderVisualizer", "InheritableSliderVisualizer" -> Kind.SLIDER
            "NumberVisualizer" -> Kind.NUMBER
            "TextVisualizer" -> Kind.TEXT
            "DropdownVisualizer" -> Kind.DROPDOWN
            "RadioVisualizer" -> Kind.RADIO
            "MultiSelectDropdownVisualizer" -> Kind.MULTI
            "ColorVisualizer" -> Kind.COLOR
            "KeybindVisualizer" -> Kind.KEYBIND
            "ButtonVisualizer" -> Kind.BUTTON
            "InfoVisualizer" -> Kind.INFO
            "RangeSliderVisualizer", "RangeNumberVisualizer" -> Kind.RANGE
            else -> Kind.OTHER
        }
    }

    // ---------------------------------------------------------------------------------------------- text

    /** Turns a title/description object (String, translation key, vanilla or Adventure component) into text. */
    fun text(v: Any?): String = when (v) {
        null -> ""
        is String -> if (v.isNotBlank() && '.' in v && v.none { it.isWhitespace() } && Language.getInstance().has(v)) Language.getInstance().getOrDefault(v) else v
        is Component -> v.string
        else -> runCatching {
            // Adventure ComponentLike (OneConfig's own text type): plain-serialize through its public serializer
            val ser = Class.forName("net.kyori.adventure.text.serializer.plain.PlainTextComponentSerializer")
                .getMethod("plainText").invoke(null)
            val comp = v.javaClass.getMethod("asComponent").invoke(v)
            ser.javaClass.getMethod("serialize", Class.forName("net.kyori.adventure.text.Component")).invoke(ser, comp) as String
        }.getOrElse { v.toString() }
    }

    private fun keyed(key: Any?, fallback: Any?): String {
        val k = (key as? String)?.trim()
        if (!k.isNullOrEmpty() && Language.getInstance().has(k)) return Language.getInstance().getOrDefault(k)
        return text(fallback)
    }

    fun title(n: Node): String = keyed(n.getMetadata<Any?>("titleKey"), n.title ?: n.id ?: "")
    fun description(n: Node): String? {
        val key = n.getMetadata<Any?>("descriptionKey")
        if (key == null && n.description == null) return null
        return keyed(key, n.description).takeIf { it.isNotBlank() }
    }
    fun group(n: Node, meta: String): String = keyed(n.getMetadata<Any?>("${meta}Key"), n.getMetadata<String>(meta) ?: DEFAULT_GROUP).ifBlank { DEFAULT_GROUP }
    fun metaString(n: Node, key: String): String? = n.getMetadata<Any?>(key)?.let { keyed(n.getMetadata<Any?>("${key}Key"), it) }?.takeIf { it.isNotBlank() }

    // ---------------------------------------------------------------------------------------------- values

    /** The value to show (a mod switched off keeps the user's own value in "heldValue"). */
    fun shown(p: Property<*>): Any? {
        val held = p.getMetadata<Any?>("heldValue") ?: return p.get()
        return runCatching { held.javaClass.getMethod("getValue").invoke(held) }.getOrElse { p.get() }
    }

    fun hidden(p: Property<*>): Boolean = p.getMetadata<Any?>("hidden").let { it != null && it != false } || p.display == Property.Display.HIDDEN
    fun disabled(p: Property<*>): Boolean = p.display == Property.Display.DISABLED

    @Suppress("UNCHECKED_CAST")
    fun set(p: Property<*>, value: Any?): Boolean = runCatching {
        (p as Property<Any?>).set(value)
        true
    }.getOrElse { Vesper.log.warn("VesperConfig: couldn't set {}", p.id, it); false }

    /** Converts a slider/number float into the property's own numeric type. */
    fun number(p: Property<*>, v: Float): Any = when (p.type) {
        Int::class.javaPrimitiveType, Int::class.javaObjectType -> Math.round(v)
        Long::class.javaPrimitiveType, Long::class.javaObjectType -> Math.round(v.toDouble())
        Double::class.javaPrimitiveType, Double::class.javaObjectType -> v.toDouble()
        Short::class.javaPrimitiveType, Short::class.javaObjectType -> Math.round(v).toShort()
        Byte::class.javaPrimitiveType, Byte::class.javaObjectType -> Math.round(v).toByte()
        else -> v
    }

    fun isWhole(p: Property<*>): Boolean = p.type in setOf<Class<*>?>(Int::class.javaPrimitiveType, Int::class.javaObjectType, Long::class.javaPrimitiveType,
        Long::class.javaObjectType, Short::class.javaPrimitiveType, Short::class.javaObjectType, Byte::class.javaPrimitiveType, Byte::class.javaObjectType)

    fun min(p: Property<*>, def: Float = 0f) = bound(p, "min", (p.getMetadata<Any?>("min") as? Number)?.toFloat() ?: def)
    fun max(p: Property<*>, def: Float = 100f) = bound(p, "max", (p.getMetadata<Any?>("max") as? Number)?.toFloat() ?: def)
    fun step(p: Property<*>) = (p.getMetadata<Any?>("step") as? Number)?.toFloat() ?: 0f
    fun unit(p: Property<*>) = metaString(p, "unit")

    /** OneConfig's SliderBounds (dynamic min/max) through its public interface, by reflection. */
    private fun bound(p: Property<*>, which: String, annotated: Float): Float {
        val b = p.getMetadata<Any?>("bounds") ?: return annotated
        return runCatching { b.javaClass.getMethod(which, Float::class.javaPrimitiveType).invoke(b, annotated) as Float }.getOrDefault(annotated)
    }

    fun options(p: Property<*>): List<String> {
        fun list(v: Any?): List<Any> = when {
            v == null -> emptyList()
            v is Iterable<*> -> v.map { it ?: "" }
            v.javaClass.isArray -> List(RArray.getLength(v)) { RArray.get(v, it) ?: "" }
            else -> emptyList()
        }
        list(p.getMetadata<Any?>("optionLabels")).takeIf { it.isNotEmpty() }?.let { l -> return l.map(::text) }
        val keys = list(p.getMetadata<Any?>("optionsKey")).map { it.toString() }
        val opts = list(p.getMetadata<Any?>("options")).mapIndexed { i, o -> keyed(keys.getOrNull(i), o) }
        if (opts.isNotEmpty()) return opts
        val enumClass = enumClass(p) ?: return emptyList()
        return enumClass.enumConstants.map { (it as Enum<*>).name.lowercase().replace('_', ' ').replaceFirstChar { c -> c.uppercase() } }
    }

    fun optionValues(p: Property<*>): List<Any>? = p.getMetadata<Any?>("optionValues").let { v ->
        when {
            v == null -> null
            v is Iterable<*> -> v.map { it ?: "" }
            v.javaClass.isArray -> List(RArray.getLength(v)) { RArray.get(v, it) ?: "" }
            else -> null
        }
    }?.takeIf { it.isNotEmpty() }

    fun enumClass(p: Property<*>): Class<*>? = when {
        p.type.isEnum -> p.type
        p.type.superclass?.isEnum == true -> p.type.superclass
        else -> null
    }

    /** Index of the current choice of a dropdown/radio (enum, String or Int backed). */
    fun choiceIndex(p: Property<*>): Int {
        val v = shown(p)
        val ec = enumClass(p)
        if (ec != null) {
            val values = optionValues(p) ?: ec.enumConstants.toList()
            return values.indexOf(v).coerceAtLeast(0)
        }
        if (v is String) return (optionValues(p) ?: options(p)).indexOf(v).coerceAtLeast(0)
        return (v as? Number)?.toInt() ?: 0
    }

    fun choose(p: Property<*>, index: Int) {
        val ec = enumClass(p)
        when {
            ec != null -> set(p, (optionValues(p) ?: ec.enumConstants.toList())[index])
            p.type == String::class.java -> set(p, (optionValues(p) ?: options(p)).getOrElse(index) { options(p)[index] })
            else -> set(p, index)
        }
    }

    // ---------------------------------------------------------------------------------------------- pages

    sealed interface Row
    data class Leaf(val prop: Property<*>) : Row
    /** A nested tree: accordion, or a sub-page when [submenu]. [head] is the switch/primary on its header. */
    data class Group(val tree: Tree, val head: Property<*>?, val submenu: Boolean) : Row
    data class Section(val name: String, val rows: List<Row>)
    data class Tab(val name: String, val sections: List<Section>)

    fun isRenderable(p: Property<*>) = p.getMetadata<Any?>("visualizer") != null &&
        p.getMetadata<Any?>("hidden").let { it == null || it == false }

    fun isSubmenu(t: Tree) = t.getMetadata<Any?>("submenu") == true

    @Suppress("UNCHECKED_CAST")
    fun head(t: Tree): Property<*>? {
        (t.getMetadata<Any?>("enableToggle") as? Property<*>)?.let { return it }
        val props = t.map.values.filterIsInstance<Property<*>>()
        return props.firstOrNull { it.getMetadata<Any?>("primary") == true }
            ?: props.firstOrNull { (it.type == Boolean::class.javaPrimitiveType || it.type == Boolean::class.javaObjectType) &&
                it.getMetadata<Any?>("visualizer") == null && it.getMetadata<Any?>("masterToggle") == null }
    }

    /** Rows of a group's body, without its head. */
    fun body(t: Tree, head: Property<*>?): List<Row> = t.map.values.mapNotNull { n ->
        when {
            n === head -> null
            n is Property<*> -> if (isRenderable(n)) Leaf(n) else null
            n is Tree -> groupRow(n)
            else -> null
        }
    }

    private fun groupRow(t: Tree): Group? {
        if (t.getMetadata<Any?>("hidden").let { it != null && it != false }) return null
        val h = head(t)
        val sub = isSubmenu(t)
        if (h == null && body(t, h).isEmpty()) return null
        return Group(t, h, sub)
    }

    /** Splits a tree into tabs (category) and sections (subcategory), in the tree's own order. */
    fun tabs(tree: Tree, exclude: Node? = null): List<Tab> {
        val grouped = LinkedHashMap<String, LinkedHashMap<String, MutableList<Row>>>()
        for (n in tree.map.values) {
            if (n === exclude) continue
            val row: Row = when (n) {
                is Property<*> -> if (isRenderable(n)) Leaf(n) else continue
                is Tree -> groupRow(n) ?: continue
                else -> continue
            }
            grouped.getOrPut(group(n, "category")) { LinkedHashMap() }.getOrPut(group(n, "subcategory")) { ArrayList() } += row
        }
        return grouped.map { (c, subs) -> Tab(c, subs.map { (s, rows) -> Section(s, rows) }) }
    }

    /** Every renderable property below [tree] (for search and counts). */
    fun allProps(tree: Tree): List<Property<*>> {
        val out = ArrayList<Property<*>>()
        fun walk(t: Tree) { for (n in t.map.values) when (n) { is Property<*> -> if (isRenderable(n)) out += n; is Tree -> walk(n) } }
        walk(tree)
        return out
    }

    // ---------------------------------------------------------------------------------------------- saving

    /** Trees changed since the last save; written on close (and every few seconds while open, see [flush]). */
    private val dirty = java.util.Collections.newSetFromMap(java.util.IdentityHashMap<Tree, Boolean>())
    @Volatile var changes = 0
        private set

    fun markDirty(t: Tree) { changes++; synchronized(dirty) { dirty += t } }

    fun flush() {
        val trees = synchronized(dirty) { dirty.toList().also { dirty.clear() } }
        for (t in trees) runCatching { ConfigManager.active().save(t) }
            .onFailure { Vesper.log.warn("VesperConfig: couldn't save {}", t.id, it) }
    }

    fun categoryName(c: Config.Category?): String {
        val raw = c?.name ?: return "Other"
        val t = text(raw)
        if (t != raw || !raw.contains('.')) return t
        // untranslated key such as "oneconfig.qol"
        return when (val k = raw.substringAfterLast('.')) { "qol" -> "QoL"; "hud" -> "HUD"; else -> k.replaceFirstChar { it.uppercase() } }
    }

    // ---------------------------------------------------------------------------------------------- keybind conflicts

    private var bindCache: Pair<Int, List<Pair<Property<*>, org.polyfrost.oneconfig.api.ui.v1.keybind.OneConfigKeybind>>>? = null

    /** Keybind properties of every given tree (by value), cached per [rev]. */
    fun keybinds(rev: Int, trees: () -> List<Tree>): List<Pair<Property<*>, org.polyfrost.oneconfig.api.ui.v1.keybind.OneConfigKeybind>> {
        bindCache?.takeIf { it.first == rev }?.let { return it.second }
        val list = trees().flatMap { t -> allProps(t).filter { kindOf(it) == Kind.KEYBIND } }
            .mapNotNull { p -> (p.get() as? org.polyfrost.oneconfig.api.ui.v1.keybind.OneConfigKeybind)?.let { p to it } }
        bindCache = rev to list
        return list
    }
}
