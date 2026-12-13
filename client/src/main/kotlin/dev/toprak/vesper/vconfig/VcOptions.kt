@file:OptIn(org.polyfrost.oneconfig.api.ui.v1.ExperimentalOneConfigUiApi::class)

package dev.toprak.vesper.vconfig

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.expandVertically
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.shrinkVertically
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicText
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.layout.boundsInRoot
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.toprak.vesper.Vesper
import dev.toprak.vesper.ui.Icon
import dev.toprak.vesper.ui.Icons
import dev.toprak.vesper.ui.lerpColor
import dev.toprak.vesper.ui.textStyle
import net.minecraft.client.Minecraft
import org.polyfrost.compose.render.PolyColor
import org.polyfrost.oneconfig.api.config.v1.Property
import org.polyfrost.oneconfig.api.config.v1.Tree
import org.polyfrost.oneconfig.api.ui.v1.keybind.KeybindManager
import org.polyfrost.oneconfig.api.ui.v1.keybind.OneConfigKeybind
import dev.toprak.vesper.ui.VesperTokens.Color_ as C
import dev.toprak.vesper.ui.VesperTokens.Motion as M
import dev.toprak.vesper.ui.VesperTokens.Radius as R
import dev.toprak.vesper.ui.VesperTokens.Space as S
import dev.toprak.vesper.ui.VesperTokens.Type as T
import java.lang.reflect.Array as RArray

/** One section of a mod page: optional subheader and its rows on one glass card. */
@Composable
internal fun SectionCard(title: String?, rows: List<Oc.Row>, st: VcState, root: Tree) {
    val visible = rows.filter { r -> when (r) { is Oc.Leaf -> !Oc.hidden(r.prop); is Oc.Group -> r.head == null || !Oc.hidden(r.head) } }
    if (visible.isEmpty()) return
    Column(Modifier.fillMaxWidth()) {
        if (title != null) {
            BasicText(title.uppercase(), Modifier.padding(start = 4.dp, bottom = 8.dp),
                style = textStyle(T.caption, C.textSecondary, FontWeight.SemiBold, tracking = 0.08f, family = T.display))
        }
        val shape = RoundedCornerShape(R.lg)
        Column(Modifier.fillMaxWidth().clip(shape).background(C.surface.copy(alpha = 0.72f), shape).border(1.dp, C.stroke, shape)) {
            visible.forEachIndexed { i, r ->
                if (i > 0) Box(Modifier.fillMaxWidth().padding(horizontal = 16.dp).height(1.dp).background(C.stroke.copy(alpha = 0.7f)))
                when (r) {
                    is Oc.Leaf -> OptionRow(r.prop, st, root)
                    is Oc.Group -> GroupRow(r, st, root)
                }
            }
        }
    }
}

@Composable
internal fun GroupRow(g: Oc.Group, st: VcState, root: Tree) {
    @Suppress("UNUSED_VARIABLE") val rev = st.revision
    val title = Oc.title(g.tree)
    val desc = Oc.description(g.tree)
    val (src, lit, focused) = rememberHover()
    if (g.submenu) {
        // a sub-page: the row opens it (breadcrumb in the header)
        Row(
            Modifier.fillMaxWidth().heightIn(min = 52.dp).background(C.surfaceHover.copy(alpha = 0.5f * lit))
                .then(if (focused) Modifier.border(2.dp, C.focus) else Modifier)
                .clickable(interactionSource = src, indication = null) { st.push(g.tree) }
                .padding(horizontal = 16.dp, vertical = 10.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Column(Modifier.weight(1f)) {
                BasicText(title, style = textStyle(T.body, C.text, FontWeight.Medium))
                if (desc != null) BasicText(desc, style = textStyle(T.caption, C.textMuted, lineHeight = 1.35f), maxLines = 2, overflow = TextOverflow.Ellipsis)
            }
            if (g.head != null && !Oc.hidden(g.head)) { Control(g.head, st, root); Spacer(Modifier.width(S.md)) }
            Icon(VcIcons.chevronRight, lerpColor(C.textMuted, C.text, lit), 16.dp)
        }
        return
    }
    var open by remember(g.tree) { mutableStateOf(g.tree.getMetadata<Any?>("collapsed") != true) }
    val turn by animateFloatAsState(if (open) 0f else -90f, M.press())
    Column(Modifier.fillMaxWidth()) {
        Row(
            Modifier.fillMaxWidth().heightIn(min = 52.dp).background(C.surfaceHover.copy(alpha = 0.4f * lit))
                .then(if (focused) Modifier.border(2.dp, C.focus) else Modifier)
                .clickable(interactionSource = src, indication = null) { open = !open }
                .padding(horizontal = 16.dp, vertical = 10.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Icon(VcIcons.chevronDown, C.textMuted, 15.dp, Modifier.graphicsLayer { rotationZ = turn })
            Spacer(Modifier.width(S.sm))
            Column(Modifier.weight(1f)) {
                BasicText(title, style = textStyle(T.body, C.text, FontWeight.SemiBold))
                if (desc != null) BasicText(desc, style = textStyle(T.caption, C.textMuted, lineHeight = 1.35f), maxLines = 2, overflow = TextOverflow.Ellipsis)
            }
            if (g.head != null && !Oc.hidden(g.head)) Control(g.head, st, root)
        }
        AnimatedVisibility(open, enter = expandVertically(M.page()) + fadeIn(), exit = shrinkVertically(M.page()) + fadeOut()) {
            val headOff = g.head != null && (g.head.type == Boolean::class.javaPrimitiveType || g.head.type == Boolean::class.javaObjectType) && Oc.shown(g.head) == false
            Column(Modifier.fillMaxWidth().padding(start = 18.dp).graphicsLayer { alpha = if (headOff) 0.55f else 1f }) {
                Oc.body(g.tree, g.head).forEach { r ->
                    when (r) {
                        is Oc.Leaf -> if (!Oc.hidden(r.prop)) OptionRow(r.prop, st, root)
                        is Oc.Group -> GroupRow(r, st, root)
                    }
                }
            }
        }
    }
}

/** Title + description on the left, the control on the right; info and wide controls get their own layout. */
@Composable
internal fun OptionRow(p: Property<*>, st: VcState, root: Tree, context: String? = null) {
    @Suppress("UNUSED_VARIABLE") val rev = st.revision
    if (Oc.hidden(p)) return
    val kind = Oc.kindOf(p)
    if (kind == Oc.Kind.INFO) { InfoRow(p); return }
    val enabled = !Oc.disabled(p)
    val highlighted = st.highlight === p
    Row(
        Modifier.fillMaxWidth().heightIn(min = 52.dp)
            .background(if (highlighted) C.accentSoft.copy(alpha = 0.22f) else Color.Transparent)
            .padding(horizontal = 16.dp, vertical = 10.dp)
            .graphicsLayer { alpha = if (enabled) 1f else 0.62f },
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Column(Modifier.weight(1f).padding(end = S.lg)) {
            if (context != null) BasicText(context, style = textStyle(T.caption, C.textSecondary, FontWeight.Medium), maxLines = 1)
            BasicText(Oc.title(p), style = textStyle(T.body, C.text, FontWeight.Medium), maxLines = 2, overflow = TextOverflow.Ellipsis)
            Oc.description(p)?.let { BasicText(it, style = textStyle(T.caption, C.textMuted, lineHeight = 1.35f), maxLines = 3, overflow = TextOverflow.Ellipsis) }
        }
        Box(if (VcHarness.enabled) Modifier.onGloballyPositioned { VcHarness.bounds("opt:${System.identityHashCode(p)}", it.boundsInRoot()) } else Modifier) {
            Control(p, st, root)
        }
        ResetButton(p, st, root)
    }
}

/** Reset to the default OneConfig captured for simple values (shown only when it differs). */
@Composable
private fun ResetButton(p: Property<*>, st: VcState, root: Tree) {
    @Suppress("UNUSED_VARIABLE") val rev = st.revision
    val def = p.getMetadata<Any?>("default")
    val v = Oc.shown(p)
    val simple = def is Boolean || def is Number || def is String || def is Enum<*>
    val kbDef = def as? OneConfigKeybind
    val kb = v as? OneConfigKeybind
    val kbDiffers = kbDef != null && kb != null && (!(kbDef.keyCodes ?: IntArray(0)).contentEquals(kb.keyCodes ?: IntArray(0)) ||
        !(kbDef.mouseBtns ?: IntArray(0)).contentEquals(kb.mouseBtns ?: IntArray(0)) || kbDef.mods != kb.mods)
    Spacer(Modifier.width(4.dp))
    // the slot is always there, so every control ends on the same column
    Box(Modifier.width(26.dp)) {
        if (Oc.disabled(p)) return@Box
        if (simple && def != v) IconTap(Icons.undo, "Reset to default") { st.write(p, def, root) }
        else if (kbDiffers) IconTap(Icons.undo, "Reset to default") { st.writeKeybind(p, kbDef!!.keyCodes?.clone(), kbDef.mouseBtns?.clone(), kbDef.mods, root) }
    }
}

@Composable
internal fun InfoRow(p: Property<*>) {
    val type = p.getMetadata<Any?>("type")?.toString()?.lowercase()
    val color = when (type) { "success" -> C.ok; "warning" -> C.warn; "error", "danger" -> C.danger; else -> C.focus }
    val title = Oc.title(p).takeIf { it.isNotBlank() && it != "polyui.info" }
    val desc = Oc.description(p)
    val shape = RoundedCornerShape(R.md)
    Row(
        Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 8.dp).clip(shape)
            .background(color.copy(alpha = 0.10f), shape).border(1.dp, color.copy(alpha = 0.35f), shape).padding(12.dp),
        verticalAlignment = Alignment.Top,
    ) {
        Icon(if (type == "warning" || type == "error" || type == "danger") VcIcons.alert else Icons.info, color, 17.dp)
        Spacer(Modifier.width(S.md))
        Column {
            if (title != null) BasicText(title, style = textStyle(T.bodySm, C.text, FontWeight.SemiBold))
            if (desc != null) BasicText(desc, style = textStyle(T.caption, C.textMuted, lineHeight = 1.4f))
        }
    }
}

/** The control for one property. */
@Composable
internal fun Control(p: Property<*>, st: VcState, root: Tree) {
    // Read the revision HERE, in the control's own recompose scope. 0.5.0 read it only in OptionRow: with Compose's
    // strong skipping, Control(p, st, root) got the same three instances after a write and was skipped, so a switch
    // kept its old look until the page was rebuilt (sliders looked fine only because they hold a local drag value).
    @Suppress("UNUSED_VARIABLE") val rev = st.revision
    val enabled = !Oc.disabled(p)
    val v = Oc.shown(p)
    when (Oc.kindOf(p)) {
        Oc.Kind.SWITCH -> VcSwitch(v == true, enabled, probe = "opt:${System.identityHashCode(p)}") { st.write(p, it, root) }
        Oc.Kind.CHECKBOX -> VcCheckbox(v == true, enabled, probe = "opt:${System.identityHashCode(p)}") { st.write(p, it, root) }
        Oc.Kind.SLIDER -> {
            val n = (v as? Number)?.toFloat() ?: Oc.min(p)
            VcSlider(n, Oc.min(p), Oc.max(p), Oc.step(p), Oc.isWhole(p), Oc.unit(p), enabled,
                onChange = { st.write(p, Oc.number(p, it), root, live = true) }, onCommit = { st.write(p, Oc.number(p, it), root) })
        }
        Oc.Kind.NUMBER -> {
            val n = (v as? Number)?.toFloat() ?: 0f
            VcNumber(n, Oc.min(p, -10f), Oc.max(p), Oc.step(p), Oc.isWhole(p), Oc.unit(p), enabled) { st.write(p, Oc.number(p, it), root) }
        }
        Oc.Kind.TEXT -> {
            val secure = p.getMetadata<Any?>("secure") == true
            VcTextField(v?.toString() ?: "", Oc.metaString(p, "placeholder"), enabled = enabled, secure = secure,
                onFocus = { st.typing = it }, onCommit = { s ->
                    val regex = p.getMetadata<String>("regex")
                    if (regex.isNullOrBlank() || runCatching { Regex(regex).matches(s) }.getOrDefault(true)) st.write(p, s, root)
                })
        }
        Oc.Kind.DROPDOWN -> {
            val opts = Oc.options(p)
            if (opts.isEmpty()) Unsupported(p, root) else VcDropdown(opts, Oc.choiceIndex(p), enabled, probe = "opt:${System.identityHashCode(p)}") { st.choose(p, it, root) }
        }
        Oc.Kind.RADIO -> {
            val opts = Oc.options(p)
            when {
                opts.isEmpty() -> Unsupported(p, root)
                opts.size <= 4 && opts.sumOf { it.length } <= 34 -> VcSegmented(opts, Oc.choiceIndex(p), enabled) { st.choose(p, it, root) }
                else -> VcDropdown(opts, Oc.choiceIndex(p), enabled, probe = "opt:${System.identityHashCode(p)}") { st.choose(p, it, root) }
            }
        }
        Oc.Kind.MULTI -> {
            val opts = Oc.options(p)
            val sel: Set<Int> = when (v) {
                is BooleanArray -> v.indices.filter { v[it] }.toSet()
                is Array<*> -> v.indices.filter { v[it] == true }.toSet()
                is Number -> setOf(v.toInt())
                else -> emptySet()
            }
            Box(Modifier.width(260.dp), contentAlignment = Alignment.CenterEnd) {
                VcChips(opts, sel, enabled) { i ->
                    if (v is Number) st.write(p, i, root)
                    else st.write(p, BooleanArray(opts.size) { k -> if (k == i) k !in sel else k in sel }, root)
                }
            }
        }
        Oc.Kind.COLOR -> {
            val alpha = p.getMetadata<Any?>("noAlpha") == null
            val argb = when (v) { is PolyColor -> v.rawArgb; is java.awt.Color -> v.rgb; is Number -> v.toInt(); else -> -1 }
            val chroma = (v as? PolyColor)?.chroma
            VcColor(argb, alpha, enabled, chroma, if (v is PolyColor) ({ on -> st.write(p, PolyColor(v.rawArgb, on, v.chromaSpeed), root) }) else null) { c ->
                val out: Any = when {
                    p.type == PolyColor::class.java || v is PolyColor -> PolyColor(c, (v as? PolyColor)?.chroma ?: false, (v as? PolyColor)?.chromaSpeed ?: 1f)
                    p.type == java.awt.Color::class.java || v is java.awt.Color -> java.awt.Color(c, true)
                    else -> c
                }
                st.write(p, out, root)
            }
        }
        Oc.Kind.KEYBIND -> {
            val kb = v as? OneConfigKeybind
            val conflict = kb != null && st.keybindConflicts(p, kb).isNotEmpty()
            VcKeybind(kb?.displayName() ?: "None", st.recording?.target === p, conflict, enabled,
                onRecord = { st.recordProperty(p, root) }, onReset = null) // reset lives in the row's reset slot
        }
        Oc.Kind.BUTTON -> {
            val text = Oc.metaString(p, "text") ?: Oc.title(p)
            VcButton(text, enabled = enabled) {
                val r: Runnable? = p.getMetadata<Runnable>("runnable") ?: (v as? Runnable)
                Minecraft.getInstance().schedule {
                    runCatching { r?.run() }.onFailure { Vesper.log.warn("VesperConfig: button {} failed", p.id, it) }
                    st.revision++
                }
            }
        }
        Oc.Kind.RANGE -> {
            val nums: List<Float> = when (v) {
                is FloatArray -> v.toList(); is IntArray -> v.map { it.toFloat() }; is DoubleArray -> v.map { it.toFloat() }
                is Array<*> -> v.mapNotNull { (it as? Number)?.toFloat() }; is Iterable<*> -> v.mapNotNull { (it as? Number)?.toFloat() }
                else -> emptyList()
            }
            if (nums.size < 2) Unsupported(p, root)
            else VcRange(nums[0], nums[1], Oc.min(p), Oc.max(p), Oc.step(p), v is IntArray, enabled) { a, b ->
                val out: Any = when (v) {
                    is FloatArray -> floatArrayOf(a, b); is IntArray -> intArrayOf(Math.round(a), Math.round(b)); is DoubleArray -> doubleArrayOf(a.toDouble(), b.toDouble())
                    is Array<*> -> RArray.newInstance(v.javaClass.componentType, 2).also { arr ->
                        RArray.set(arr, 0, convertLike(v.firstOrNull(), a)); RArray.set(arr, 1, convertLike(v.firstOrNull(), b))
                    }
                    else -> listOf(convertLike((v as Iterable<*>).firstOrNull(), a), convertLike(v.firstOrNull(), b))
                }
                st.write(p, out, root)
            }
        }
        Oc.Kind.INFO -> {}
        Oc.Kind.OTHER -> Unsupported(p, root)
    }
}

private fun convertLike(sample: Any?, v: Float): Any = when (sample) {
    is Int -> Math.round(v); is Double -> v.toDouble(); is Long -> Math.round(v.toDouble()); else -> v
}

/** Option types VesperConfig doesn't draw (lists, files, item/effect pickers): value summary + OneConfig's editor. */
@Composable
private fun Unsupported(p: Property<*>, root: Tree) {
    val v = Oc.shown(p)
    val summary = when {
        v == null -> "—"
        v.javaClass.isArray -> "${RArray.getLength(v)} entries"
        v is Collection<*> -> "${v.size} entries"
        else -> v.toString().take(28)
    }
    Row(verticalAlignment = Alignment.CenterVertically) {
        BasicText(summary, style = textStyle(T.bodySm, C.textMuted, tabular = true), maxLines = 1)
        Spacer(Modifier.width(S.sm))
        VcButton("Edit in OneConfig", VcIcons.external) { Minecraft.getInstance().schedule { OcHooks.openClassic(root.id) } }
    }
}

@Composable
internal fun Breadcrumb(parts: List<String>, onPick: (Int) -> Unit) {
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(4.dp)) {
        parts.forEachIndexed { i, s ->
            if (i > 0) Icon(VcIcons.chevronRight, C.textFaint, 12.dp)
            val last = i == parts.lastIndex
            val (src, lit, _) = rememberHover()
            BasicText(s, Modifier.clickable(interactionSource = src, indication = null, enabled = !last) { onPick(i) },
                style = textStyle(T.caption, if (last) C.text else lerpColor(C.textMuted, C.text, lit), if (last) FontWeight.SemiBold else FontWeight.Normal), maxLines = 1)
        }
    }
}
