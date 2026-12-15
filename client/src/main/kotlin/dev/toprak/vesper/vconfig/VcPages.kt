@file:OptIn(org.polyfrost.oneconfig.api.ui.v1.ExperimentalOneConfigUiApi::class)

package dev.toprak.vesper.vconfig

import androidx.compose.foundation.background
import androidx.compose.foundation.border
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
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.toprak.vesper.Vesper
import dev.toprak.vesper.ui.textStyle
import net.minecraft.client.KeyMapping
import net.minecraft.client.Minecraft
import org.polyfrost.oneconfig.api.config.v1.ConfigManager
import org.polyfrost.oneconfig.api.config.v1.Property
import org.polyfrost.oneconfig.api.config.v1.Tree
import org.polyfrost.oneconfig.api.ui.v1.keybind.KeybindManager
import org.polyfrost.oneconfig.api.ui.v1.keybind.OneConfigKeybind
import dev.toprak.vesper.ui.VesperTokens.Color_ as C
import dev.toprak.vesper.ui.VesperTokens.Radius as R
import dev.toprak.vesper.ui.VesperTokens.Space as S
import dev.toprak.vesper.ui.VesperTokens.Type as T

@Composable
internal fun GroupLabel(text: String) {
    BasicText(text.uppercase(), Modifier.padding(start = 4.dp, bottom = 8.dp),
        style = textStyle(T.caption, C.textSecondary, FontWeight.SemiBold, tracking = 0.08f, family = T.display))
}

@Composable
internal fun Card(content: @Composable () -> Unit) {
    val shape = RoundedCornerShape(R.lg)
    Column(Modifier.fillMaxWidth().clip(shape).background(C.surface.copy(alpha = 0.72f), shape).border(1.dp, C.stroke, shape)) { content() }
}

@Composable
internal fun Divider() = Box(Modifier.fillMaxWidth().padding(horizontal = 16.dp).height(1.dp).background(C.stroke.copy(alpha = 0.7f)))

// ------------------------------------------------------------------------------------------------- keybinds

/** Keybind options of every OneConfig tree (mods, OneConfig itself, HUD elements), then the game's own controls. */
@Composable
internal fun KeybindsPage(st: VcState) {
    @Suppress("UNUSED_VARIABLE") val rev = st.revision
    val q = st.query.trim()
    val groups: List<Triple<String, Tree, List<Property<*>>>> = remember(st.mods, st.revision) {
        val out = ArrayList<Triple<String, Tree, List<Property<*>>>>()
        val seen = HashSet<Tree>()
        fun add(name: String, t: Tree?) {
            if (t == null || !seen.add(t)) return
            val ks = Oc.allProps(t).filter { Oc.kindOf(it) == Oc.Kind.KEYBIND }
            if (ks.isNotEmpty()) out += Triple(name, t, ks)
        }
        // OneConfig's own preferences hold its menu key (the VesperConfig key) and the HUD editor keys
        runCatching {
            listOf(ConfigManager.core(), ConfigManager.internal(), ConfigManager.active()).flatMap { it.trees() }
                .firstOrNull { it.id == "oneconfig.json" }
        }.getOrNull()?.let { add("OneConfig", it) }
        st.mods.forEach { e -> add(e.title, e.tree) }
        Huds.all().forEach { h -> add("${h.title ?: "HUD"} (HUD)", h.tree) }
        out
    }
    var any = false
    for ((name, root, props) in groups) {
        val shown = props.filter { !Oc.hidden(it) && (q.isEmpty() || name.contains(q, true) || Oc.title(it).contains(q, true)) }
        if (shown.isEmpty()) continue
        any = true
        for ((sub, list) in shown.groupBy { Oc.group(it, "subcategory") }) {
            Column {
                GroupLabel(if (sub == Oc.DEFAULT_GROUP) name else "$name · $sub")
                Card { list.forEachIndexed { i, p -> if (i > 0) Divider(); OptionRow(p, st, root) } }
            }
        }
    }
    // the game's controls (vanilla and every Fabric mod's KeyMapping)
    val mc = Minecraft.getInstance()
    val byCat = remember(st.revision) {
        mc.options.keyMappings.groupBy { runCatching { it.category.label().string }.getOrElse { "Other" } }
    }
    for ((cat, keys) in byCat) {
        val shown = keys.filter { q.isEmpty() || cat.contains(q, true) || net.minecraft.network.chat.Component.translatable(it.name).string.contains(q, true) }
        if (shown.isEmpty()) continue
        any = true
        Column {
            GroupLabel("Minecraft · $cat")
            Card { shown.forEachIndexed { i, k -> if (i > 0) Divider(); VanillaKeyRow(st, k) } }
        }
    }
    if (!any) Empty("No keybinds match “$q”.")
}

@Composable
private fun VanillaKeyRow(st: VcState, k: KeyMapping) {
    val conflict = remember(st.revision) {
        !k.isUnbound && Minecraft.getInstance().options.keyMappings.any { it !== k && it.same(k) }
    }
    Row(Modifier.fillMaxWidth().heightIn(min = 48.dp).padding(horizontal = 16.dp, vertical = 8.dp), verticalAlignment = Alignment.CenterVertically) {
        BasicText(net.minecraft.network.chat.Component.translatable(k.name).string, Modifier.weight(1f),
            style = textStyle(T.body, C.text, FontWeight.Medium), maxLines = 1, overflow = TextOverflow.Ellipsis)
        VcKeybind(k.translatedKeyMessage.string.ifBlank { "None" }, st.recording?.target === k, conflict, true,
            onRecord = { st.recordVanilla(k) }, onReset = null)
        Spacer(Modifier.width(4.dp))
        Box(Modifier.width(26.dp)) {
            if (!k.isDefault) IconTap(dev.toprak.vesper.ui.Icons.undo, "Reset to default") {
                k.setKey(k.defaultKey); KeyMapping.resetMapping(); Minecraft.getInstance().options.save(); st.revision++
            }
        }
    }
}

// ------------------------------------------------------------------------------------------------- profiles

/** OneConfig profiles: whole sets of every mod's settings (ConfigManager's profile API). */
@Composable
internal fun ProfilesPage(st: VcState) {
    @Suppress("UNUSED_VARIABLE") val rev = st.revision
    val profiles = remember(st.revision) { runCatching { ConfigManager.profiles() }.getOrElse { emptyList() } }
    val active = remember(st.revision) { runCatching { ConfigManager.activeProfile() }.getOrNull() }
    var newName by remember { mutableStateOf("") }
    var renaming by remember { mutableStateOf<String?>(null) }
    var confirmDelete by remember { mutableStateOf<String?>(null) }
    fun refresh() { st.revision++ }
    fun safe(what: String, block: () -> Unit) = runCatching(block).onFailure {
        Vesper.log.warn("VesperConfig: profile action '{}' failed", what, it); st.say("Couldn't $what")
    }.isSuccess

    Row(verticalAlignment = Alignment.CenterVertically) {
        VcTextField(newName, "New profile name", width = 240.dp, onFocus = { st.typing = it }, onCommit = { newName = it }, onLive = { newName = it })
        Spacer(Modifier.width(S.sm))
        VcButton("Create profile", primary = true, enabled = newName.isNotBlank() && newName.trim() !in profiles) {
            val n = newName.trim()
            if (safe("create the profile") { ConfigManager.createProfile(n) }) { st.say("Created “$n”"); newName = "" }
            refresh()
        }
    }
    if (profiles.isEmpty()) { Empty("No profiles yet. OneConfig uses its default settings."); return }
    Column {
        GroupLabel("Profiles")
        Card {
            profiles.forEachIndexed { i, name ->
                if (i > 0) Divider()
                val isActive = name == active
                Row(Modifier.fillMaxWidth().heightIn(min = 54.dp).padding(horizontal = 16.dp, vertical = 8.dp), verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    val fav = runCatching { ConfigManager.isFavoriteProfile(name) }.getOrDefault(false)
                    IconTap(VcIcons.star, "Favourite") { safe("change the favourite") { ConfigManager.setFavoriteProfile(name, !fav) }; refresh() }
                    if (renaming == name) {
                        VcTextField(name, width = 200.dp, onFocus = { st.typing = it }, onCommit = { nn ->
                            val n = nn.trim()
                            if (n.isNotEmpty() && n != name && n !in profiles) safe("rename the profile") { ConfigManager.renameProfile(name, n) }
                            renaming = null; refresh()
                        })
                        Spacer(Modifier.weight(1f))
                    } else {
                        Column(Modifier.weight(1f)) {
                            // OneConfig's default profile is stored under an empty name: a fresh install showed a blank row
                            BasicText(name.ifBlank { "Default" }, style = textStyle(T.body, C.text, if (isActive) FontWeight.SemiBold else FontWeight.Medium), maxLines = 1, overflow = TextOverflow.Ellipsis)
                            if (isActive) BasicText("Active", style = textStyle(T.caption, C.ok, FontWeight.Medium))
                        }
                    }
                    if (!isActive) VcButton("Switch to") {
                        if (safe("switch profiles") { Oc.flush(); ConfigManager.openProfile(name) }) st.say("Switched to “${name.ifBlank { "Default" }}”")
                        refresh(); st.reloadMods()
                    }
                    IconTap(VcIcons.pencil, "Rename") { renaming = name }
                    IconTap(VcIcons.copy, "Duplicate") {
                        val base = name.ifBlank { "Default" }
                        var n = "$base copy"; var k = 2
                        while (n in profiles) n = "$base copy ${k++}"
                        if (safe("duplicate the profile") { ConfigManager.cloneProfile(name, n) }) st.say("Duplicated as “$n”")
                        refresh()
                    }
                    if (!isActive) {
                        if (confirmDelete == name) VcButton("Delete for good", VcIcons.trash, danger = true) {
                            if (safe("delete the profile") { ConfigManager.deleteProfile(name) }) st.say("Deleted “$name”")
                            confirmDelete = null; refresh()
                        } else IconTap(VcIcons.trash, "Delete") { confirmDelete = name }
                    }
                }
            }
        }
    }
    BasicText("Switching a profile swaps every mod's settings at once. Your current values are saved first.",
        style = textStyle(T.caption, C.textMuted))
}

@Suppress("unused")
private fun keybindOf(p: Property<*>) = p.get() as? OneConfigKeybind
@Suppress("unused")
private val km = KeybindManager::class
