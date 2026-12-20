@file:OptIn(androidx.compose.foundation.layout.ExperimentalLayoutApi::class)

package dev.toprak.vesper.vconfig

import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.Image
import androidx.compose.foundation.ScrollState
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicText
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.FilterQuality
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.layout.boundsInRoot
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import dev.toprak.vesper.Vesper
import dev.toprak.vesper.account.AccountsPage
import dev.toprak.vesper.ui.Icon
import dev.toprak.vesper.ui.Icons
import dev.toprak.vesper.ui.LineIcon
import dev.toprak.vesper.ui.StarMark
import dev.toprak.vesper.ui.lerpColor
import dev.toprak.vesper.ui.kit.scrollThumb
import dev.toprak.vesper.ui.textStyle
import kotlinx.coroutines.delay
import net.minecraft.client.Minecraft
import org.polyfrost.compose.minecraft.mc.McPlayerFace
import org.polyfrost.oneconfig.api.config.v1.Property
import org.polyfrost.oneconfig.api.config.v1.Tree
import dev.toprak.vesper.ui.VesperTokens.Color_ as C
import dev.toprak.vesper.ui.VesperTokens.Motion as M
import dev.toprak.vesper.ui.VesperTokens.Radius as R
import dev.toprak.vesper.ui.VesperTokens.Space as S
import dev.toprak.vesper.ui.VesperTokens.Type as T

@Composable
internal fun VcRoot(screen: VcScreen, st: VcState) {
    val appear = remember { Animatable(0f) }
    LaunchedEffect(Unit) { appear.animateTo(1f, M.page()) }
    screen.appear = appear.value
    val p = appear.value
    BoxWithConstraints(Modifier.fillMaxSize().background(C.bgDeep.copy(alpha = 0.45f * p)), contentAlignment = Alignment.Center) {
        // never negative (a very small window): a negative size throws inside Compose
        val w: Dp = minOf(1120.dp, maxWidth - 64.dp).coerceAtLeast(0.dp)
        val h: Dp = minOf(680.dp, maxHeight - 56.dp).coerceAtLeast(0.dp)
        val shape = RoundedCornerShape(20.dp)
        Row(
            Modifier.size(w, h)
                .then(if (VcHarness.enabled) Modifier.onGloballyPositioned { VcHarness.bounds("vc-panel", it.boundsInRoot()) } else Modifier)
                .graphicsLayer { alpha = p; val s = 0.965f + 0.035f * p; scaleX = s; scaleY = s; translationY = (1f - p) * 12.dp.toPx() }
                .cheapPanelShadow(shape)
                .clip(shape)
                .background(C.glassStrong.copy(alpha = 0.94f), shape)
                .border(1.dp, Brush.verticalGradient(0f to Color.White.copy(alpha = 0.22f), 0.3f to C.rim, 1f to C.rim), shape),
        ) {
            Sidebar(screen, st, narrow = w < 820.dp)
            Column(Modifier.weight(1f).fillMaxHeight()) {
                Header(screen, st)
                Box(Modifier.weight(1f).fillMaxWidth()) {
                    Content(st)
                    Box(Modifier.align(Alignment.BottomCenter).fillMaxWidth().height(44.dp)
                        .background(Brush.verticalGradient(0f to Color.Transparent, 1f to Color(0xF2121720))))
                    Toast(st, Modifier.align(Alignment.BottomCenter).padding(bottom = S.lg))
                }
            }
        }
    }
}

private fun Modifier.cheapPanelShadow(shape: androidx.compose.ui.graphics.Shape) = this.then(
    Modifier.background(Color.Transparent) // depth comes from the dimmed world; the rim carries the edge
)

// ------------------------------------------------------------------------------------------------- sidebar

@Composable
private fun Sidebar(screen: VcScreen, st: VcState, narrow: Boolean = false) {
    val mc = Minecraft.getInstance()
    // a small window (640x480, 854x480) gets a narrower sidebar: at 212 dp it took a third of the panel and every
    // option description wrapped into a column a few words wide
    Column(
        Modifier.width(if (narrow) 158.dp else 212.dp).fillMaxHeight().background(C.bgDeep.copy(alpha = 0.55f))
            .padding(horizontal = if (narrow) 8.dp else 12.dp, vertical = if (narrow) 12.dp else 18.dp),
    ) {
        Row(Modifier.padding(start = if (narrow) 4.dp else 8.dp, bottom = if (narrow) 12.dp else 22.dp), verticalAlignment = Alignment.CenterVertically) {
            StarMark(C.text, if (narrow) 14.dp else 16.dp)
            Spacer(Modifier.width(if (narrow) 8.dp else 10.dp))
            // one line always (the narrow sidebar wrapped it into "Con / fig")
            val fs = if (narrow) 13.sp else 15.sp
            BasicText("VESPER", style = textStyle(fs, C.text, FontWeight.SemiBold, if (narrow) 0.1f else 0.16f, family = T.display), maxLines = 1, softWrap = false)
            Spacer(Modifier.width(if (narrow) 4.dp else 6.dp))
            BasicText("Config", style = textStyle(fs, C.textMuted, FontWeight.Medium, family = T.display), maxLines = 1, softWrap = false, overflow = TextOverflow.Clip)
        }
        NavItem(VcIcons.grid, "Mods", st.section == VcSection.MODS, st.mods.size.takeIf { it > 0 }?.toString()) { st.section = VcSection.MODS; st.mod = null }
        NavItem(VcIcons.move, "HUD editor", st.section == VcSection.HUD) { st.section = VcSection.HUD; st.mod = null }
        NavItem(VcIcons.keyboard, "Keybinds", st.section == VcSection.KEYBINDS) { st.section = VcSection.KEYBINDS; st.mod = null }
        NavItem(VcIcons.layers, "Profiles", st.section == VcSection.PROFILES) { st.section = VcSection.PROFILES; st.mod = null }
        NavItem(Icons.users, "Accounts", st.section == VcSection.ACCOUNTS) { st.section = VcSection.ACCOUNTS; st.mod = null }
        NavItem(Icons.settings, "Vesper", st.section == VcSection.VESPER) { st.section = VcSection.VESPER; st.mod = null }
        Spacer(Modifier.weight(1f))
        // who is playing (click: accounts)
        val (src, lit, focused) = rememberHover()
        Row(
            Modifier.fillMaxWidth().clip(RoundedCornerShape(R.md)).background(C.surfaceHover.copy(alpha = 0.5f * lit), RoundedCornerShape(R.md))
                .then(if (focused) Modifier.border(2.dp, C.focus, RoundedCornerShape(R.md)) else Modifier)
                .clickable(interactionSource = src, indication = null) { st.section = VcSection.ACCOUNTS; st.mod = null }
                .padding(8.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            @Suppress("UNUSED_VARIABLE") val rev = st.revision
            McPlayerFace(mc.user.profileId, Modifier.clip(RoundedCornerShape(R.xs)), size = 28.dp)
            Spacer(Modifier.width(10.dp))
            Column(Modifier.weight(1f)) {
                BasicText(mc.user.name, style = textStyle(T.bodySm, C.text, FontWeight.SemiBold), maxLines = 1, overflow = TextOverflow.Ellipsis)
                BasicText("Switch account", style = textStyle(T.caption, C.textMuted), maxLines = 1)
            }
        }
        Spacer(Modifier.height(10.dp))
        VcButton(if (narrow) "OneConfig" else "Classic OneConfig", VcIcons.external, modifier = Modifier.fillMaxWidth()) {
            mc.schedule { screen.closeNow(); OcHooks.openClassic() }
        }
        Spacer(Modifier.height(10.dp))
        // OneConfig's additional terms ask UIs built on it to say so; we use its data model, so we credit it
        Column(Modifier.padding(horizontal = 4.dp)) {
            BasicText("Powered by OneConfig", style = textStyle(11.sp, C.textSecondary, FontWeight.Medium))
            BasicText("polyfrost.org/oneconfig", style = textStyle(11.sp, C.textFaint))
        }
    }
}

@Composable
private fun NavItem(icon: LineIcon, label: String, active: Boolean, badge: String? = null, onClick: () -> Unit) {
    val (src, lit, focused) = rememberHover()
    val on by animateFloatAsState(if (active) 1f else 0f, M.page())
    val shape = RoundedCornerShape(R.md)
    Row(
        Modifier.fillMaxWidth().height(38.dp).clip(shape)
            .background(lerpColor(C.surfaceHover.copy(alpha = 0.55f * lit), C.surfaceActive, on), shape)
            .then(if (focused) Modifier.border(2.dp, C.focus, shape) else Modifier)
            .clickable(interactionSource = src, indication = null, onClick = onClick)
            .padding(horizontal = 10.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        // the active item gets the accent bar: the one place blue is spent in the sidebar
        Box(Modifier.width(3.dp).height(16.dp).graphicsLayer { alpha = on; scaleY = 0.4f + 0.6f * on }.background(C.accent, RoundedCornerShape(2.dp)))
        Spacer(Modifier.width(8.dp))
        Icon(icon, lerpColor(C.textMuted, C.text, maxOf(on, lit)), 17.dp)
        Spacer(Modifier.width(10.dp))
        BasicText(label, Modifier.weight(1f), style = textStyle(T.body, lerpColor(C.textMuted, C.text, maxOf(on, lit)), if (active) FontWeight.SemiBold else FontWeight.Medium))
        if (badge != null) BasicText(badge, style = textStyle(T.caption, C.textFaint, tabular = true))
    }
    Spacer(Modifier.height(2.dp))
}

// ------------------------------------------------------------------------------------------------- header

@Composable
private fun Header(screen: VcScreen, st: VcState) {
    val mod = st.mod
    Row(
        Modifier.fillMaxWidth().height(68.dp).padding(start = 24.dp, end = 14.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        if (mod != null) {
            IconTap(VcIcons.chevronLeft, "Back") { screen.onClose() }
            Spacer(Modifier.width(S.sm))
            ModIcon(mod, 30.dp)
            Spacer(Modifier.width(S.md))
            Column(Modifier.weight(1f)) {
                BasicText(mod.title, style = textStyle(T.title, C.text, FontWeight.SemiBold, -0.01f, family = T.display), maxLines = 1, overflow = TextOverflow.Ellipsis)
                val crumbs = listOf(mod.category) + listOf(mod.title) + st.path.map { Oc.title(it) }
                if (st.path.isNotEmpty()) Breadcrumb(crumbs.drop(1)) { i -> while (st.path.size > i) st.path.removeAt(st.path.lastIndex) }
                else BasicText(listOfNotNull(mod.category, mod.version, mod.authors?.let { "by $it" }).joinToString("  ·  "), style = textStyle(T.caption, C.textMuted), maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
        } else {
            Column(Modifier.weight(1f)) {
                BasicText(when (st.section) {
                    VcSection.MODS -> "Mods"; VcSection.HUD -> "HUD editor"; VcSection.KEYBINDS -> "Keybinds"
                    VcSection.PROFILES -> "Profiles"; VcSection.ACCOUNTS -> "Accounts"; VcSection.VESPER -> "Vesper"
                }, style = textStyle(T.title, C.text, FontWeight.SemiBold, -0.01f, family = T.display))
                BasicText(when (st.section) {
                    VcSection.MODS -> "Every mod's settings, in one place"
                    VcSection.HUD -> "Move, snap and scale HUD elements"
                    VcSection.KEYBINDS -> "Mod and game controls"
                    VcSection.PROFILES -> "Separate sets of settings you can switch between"
                    VcSection.ACCOUNTS -> "Minecraft accounts on this computer"
                    VcSection.VESPER -> "Menus, music and this screen"
                }, style = textStyle(T.caption, C.textMuted))
            }
        }
        if (st.section == VcSection.MODS || st.section == VcSection.KEYBINDS || mod != null) {
            VcTextField(st.query, if (mod != null) "Search ${mod.title}" else if (st.section == VcSection.KEYBINDS) "Search keybinds" else "Search mods and settings",
                width = 260.dp, leading = VcIcons.search, onFocus = { st.typing = it }, onCommit = { st.query = it }, onLive = { st.query = it })
            Spacer(Modifier.width(S.sm))
        }
        if (mod != null && mod.tree != null) {
            VcButton("Classic", VcIcons.external) { Minecraft.getInstance().schedule { screen.closeNow(); OcHooks.openClassic(mod.id) } }
            Spacer(Modifier.width(S.sm))
        }
        IconTap(VcIcons.close, "Close") { Minecraft.getInstance().schedule { screen.closeNow() } }
    }
    Box(Modifier.fillMaxWidth().height(1.dp).background(C.stroke))
}

// ------------------------------------------------------------------------------------------------- content

@Composable
private fun Content(st: VcState) {
    val key = Triple(st.section, st.mod?.id, st.path.size)
    AnimatedContent(key, transitionSpec = { fadeIn(tween(140)) togetherWith fadeOut(tween(90)) }, label = "vc-page") { k ->
        val scroll = remember(k) { ScrollState(0) }
        Column(Modifier.fillMaxSize().scrollThumb(scroll).verticalScroll(scroll).padding(horizontal = 24.dp, vertical = 18.dp), verticalArrangement = Arrangement.spacedBy(18.dp)) {
            val mod = st.mod
            when {
                mod != null -> ModPage(st, mod)
                st.section == VcSection.MODS -> ModsPage(st)
                st.section == VcSection.HUD -> HudPage(st)
                st.section == VcSection.KEYBINDS -> KeybindsPage(st)
                st.section == VcSection.PROFILES -> ProfilesPage(st)
                st.section == VcSection.ACCOUNTS -> AccountsPage(onChanged = { st.revision++ }, say = st::say)
                st.section == VcSection.VESPER -> VesperPage(st)
            }
            Spacer(Modifier.height(24.dp))
        }
    }
}

@Composable
private fun Toast(st: VcState, modifier: Modifier) {
    val t = st.toast ?: return
    LaunchedEffect(st.toastAt) { delay(2600); st.toast = null }
    val shape = RoundedCornerShape(50)
    Row(modifier.clip(shape).background(C.glassStrong, shape).border(1.dp, C.rimStrong, shape).padding(horizontal = 16.dp, vertical = 9.dp),
        verticalAlignment = Alignment.CenterVertically) {
        Icon(Icons.info, C.focus, 15.dp); Spacer(Modifier.width(8.dp))
        BasicText(t, style = textStyle(T.bodySm, C.text, FontWeight.Medium))
    }
}

// ------------------------------------------------------------------------------------------------- mods

@Composable
internal fun ModIcon(e: ModEntry, size: Dp) {
    val img = remember(e.id) { Mods.icon(e) }
    val shape = RoundedCornerShape(R.sm)
    Box(Modifier.size(size).clip(shape).background(C.surfaceActive, shape), contentAlignment = Alignment.Center) {
        when {
            img != null -> Image(img, null, Modifier.fillMaxSize(), filterQuality = FilterQuality.Low)
            e.kind == ModEntry.Kind.HUD -> Icon(VcIcons.layers, C.textSecondary, size * 0.5f)
            else -> {
                val hue = ((e.title.lowercase().hashCode() and 0x7fffffff) % 360).toFloat()
                val tint = Color.hsv(hue, 0.45f, 0.85f)
                Box(Modifier.fillMaxSize().background(tint.copy(alpha = 0.16f)), contentAlignment = Alignment.Center) {
                    BasicText(e.title.take(1).uppercase(), style = textStyle((size.value * 0.45f).sp, tint, FontWeight.SemiBold, family = T.display))
                }
            }
        }
    }
}

private fun matches(q: String, vararg s: String?) = q.isBlank() || s.any { it != null && it.contains(q, ignoreCase = true) }

@Composable
private fun ModsPage(st: VcState) {
    @Suppress("UNUSED_VARIABLE") val rev = st.revision
    val favRev = runCatching { org.polyfrost.oneconfig.internal.ui.api.ModFavorites.revision }.getOrDefault(0)
    val cats = remember(st.mods) { st.mods.map { it.category }.distinct().sorted() }
    FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        Chip("All", st.category == "All") { st.category = "All" }
        Chip("Favourites", st.category == "★", icon = VcIcons.star) { st.category = "★" }
        cats.forEach { c -> Chip(c, st.category == c) { st.category = c } }
    }
    val q = st.query.trim()
    val list = remember(st.mods, st.category, q, favRev) {
        st.mods.filter { e ->
            (st.category == "All" || (st.category == "★" && Mods.isFavorite(e.favoriteKey)) || e.category == st.category) &&
                matches(q, e.title, e.id, e.description, e.authors)
        }.sortedWith(compareByDescending<ModEntry> { Mods.isFavorite(it.favoriteKey) }.thenBy { it.title.lowercase() })
    }
    if (list.isEmpty() && q.isBlank()) {
        Empty(if (st.category == "★") "No favourites yet. Star a mod to keep it at the top." else "No mods here.")
    }
    if (list.isNotEmpty()) {
        BoxWithConstraints(Modifier.fillMaxWidth()) {
            // one column when two would leave a card too narrow for its name (small windows: "Actio…", "Boss…")
            val cols = (maxWidth / 270.dp).toInt().coerceAtLeast(1)
            val cw = (maxWidth - 12.dp * (cols - 1)) / cols
            FlowRow(horizontalArrangement = Arrangement.spacedBy(12.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
                list.forEach { e -> ModCard(st, e, cw) }
            }
        }
    }
    if (q.length >= 2) SettingsResults(st, q)
}

@Composable
private fun ModCard(st: VcState, e: ModEntry, width: Dp) {
    val (src, lit, focused) = rememberHover()
    val shape = RoundedCornerShape(R.lg)
    val fav = Mods.isFavorite(e.favoriteKey)
    Row(
        Modifier.width(width).height(70.dp)
            .graphicsLayer { translationY = -2.dp.toPx() * lit }
            .clip(shape)
            .background(lerpColor(C.surface.copy(alpha = 0.75f), C.surfaceHover, lit), shape)
            .border(if (focused) 2.dp else 1.dp, if (focused) C.focus else lerpColor(C.stroke, C.strokeStrong, lit), shape)
            .clickable(interactionSource = src, indication = null) { st.query = ""; st.openMod(e) }
            .onGloballyPositioned { VcHarness.bounds("mod:${e.id}", it.boundsInRoot()) }
            .padding(horizontal = 12.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        ModIcon(e, 40.dp)
        Spacer(Modifier.width(12.dp))
        Column(Modifier.weight(1f)) {
            // softWrap off: one line cut at the character, not at the last word that fits
            BasicText(e.title, style = textStyle(T.body, C.text, FontWeight.SemiBold), maxLines = 1, softWrap = false, overflow = TextOverflow.Ellipsis)
            val sub = when (e.kind) {
                ModEntry.Kind.SCREEN -> "Own settings screen"
                ModEntry.Kind.HUD -> "HUD elements"
                else -> if (st.category == "All" || st.category == "★") e.category else (e.version ?: e.category)
            }
            BasicText(sub, style = textStyle(T.caption, C.textMuted), maxLines = 1, softWrap = false, overflow = TextOverflow.Ellipsis)
        }
        Spacer(Modifier.width(8.dp))
        // fixed slots (switch | star) so every card's controls line up
        Box(Modifier.width(44.dp), contentAlignment = Alignment.Center) {
            val t = e.toggle
            if (t != null) {
                @Suppress("UNUSED_VARIABLE") val rev = st.revision
                VcSwitch(runCatching { t.isEnabled }.getOrDefault(true)) { on ->
                    runCatching { t.setEnabled(on) }.onFailure { st.say("Couldn't switch ${e.title}") }; st.revision++
                }
            } else if (e.kind == ModEntry.Kind.SCREEN) Icon(VcIcons.external, C.textMuted, 14.dp)
        }
        val (fsrc, flit, _) = rememberHover()
        Box(Modifier.size(28.dp).clip(CircleShape).background(C.surfaceHover.copy(alpha = 0.7f * flit), CircleShape)
            .clickable(interactionSource = fsrc, indication = null) { Mods.toggleFavorite(e.favoriteKey); st.revision++ },
            contentAlignment = Alignment.Center) {
            Icon(VcIcons.star, if (fav) C.warn else lerpColor(C.textSecondary, C.text, flit), 15.dp, filled = fav)
        }
    }
}

/** Global search: options of every mod whose title, description, section or mod name match. */
@Composable
private fun SettingsResults(st: VcState, q: String) {
    val hits = remember(st.mods, q) {
        val out = ArrayList<Triple<ModEntry, Property<*>, String>>()
        for (e in st.mods) {
            val t = e.tree ?: continue
            for (p in Oc.allProps(t)) {
                if (Oc.hidden(p)) continue
                val title = Oc.title(p)
                if (matches(q, title, Oc.description(p), Oc.group(p, "subcategory").takeIf { it != Oc.DEFAULT_GROUP })) {
                    val cat = Oc.group(p, "category")
                    out += Triple(e, p, e.title + if (cat != Oc.DEFAULT_GROUP) "  ›  $cat" else "")
                }
                if (out.size >= 60) break
            }
            if (out.size >= 60) break
        }
        out
    }
    if (hits.isEmpty()) { Empty("No settings match “$q”."); return }
    BasicText("SETTINGS", style = textStyle(T.caption, C.textSecondary, FontWeight.SemiBold, tracking = 0.08f, family = T.display))
    val shape = RoundedCornerShape(R.lg)
    Column(Modifier.fillMaxWidth().clip(shape).background(C.surface.copy(alpha = 0.72f), shape).border(1.dp, C.stroke, shape)) {
        hits.forEachIndexed { i, (e, p, ctx) ->
            if (i > 0) Box(Modifier.fillMaxWidth().padding(horizontal = 16.dp).height(1.dp).background(C.stroke.copy(alpha = 0.7f)))
            OptionRow(p, st, e.tree!!, context = ctx)
        }
    }
}

@Composable
internal fun Empty(text: String) {
    Box(Modifier.fillMaxWidth().padding(vertical = 40.dp), contentAlignment = Alignment.Center) {
        BasicText(text, style = textStyle(T.body, C.textMuted))
    }
}

// ------------------------------------------------------------------------------------------------- mod page

@Composable
private fun ModPage(st: VcState, e: ModEntry) {
    val root = e.tree ?: return
    val page: Tree = st.path.lastOrNull() ?: root
    val head = if (st.path.isNotEmpty()) Oc.head(page) else null
    val tabs = remember(page, st.revision / 1_000_000) { Oc.tabs(page, exclude = head) }
    val q = st.query.trim()
    if (head != null && !Oc.hidden(head)) SectionCard(null, listOf(Oc.Leaf(head)), st, root)
    if (q.isNotEmpty()) {
        val hits = Oc.allProps(page).filter { !Oc.hidden(it) && matches(q, Oc.title(it), Oc.description(it), Oc.group(it, "subcategory")) }
        if (hits.isEmpty()) Empty("Nothing in ${e.title} matches “$q”.")
        else SectionCard("${hits.size} matching", hits.map { Oc.Leaf(it) }, st, root)
        return
    }
    if (tabs.isEmpty()) { Empty("${e.title} has no settings here."); return }
    if (tabs.size > 1) {
        // one line of tabs that scrolls sideways when a mod has many (Chatting has 9: at 854x480 the last ones
        // wrapped onto two lines or were squeezed to one letter per line)
        Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
            tabs.forEachIndexed { i, t -> TabItem(t.name, st.tab == i) { st.tab = i } }
        }
    }
    val tab = tabs[st.tab.coerceIn(0, tabs.lastIndex)]
    val many = tab.sections.size > 1 || tab.sections.any { it.name != Oc.DEFAULT_GROUP }
    tab.sections.forEach { s -> SectionCard(if (many) s.name else null, s.rows, st, root) }
}

@Composable
private fun TabItem(label: String, active: Boolean, onClick: () -> Unit) {
    val (src, lit, focused) = rememberHover()
    val on by animateFloatAsState(if (active) 1f else 0f, M.page())
    Column(Modifier.clickable(interactionSource = src, indication = null, onClick = onClick).padding(horizontal = 10.dp, vertical = 6.dp),
        horizontalAlignment = Alignment.CenterHorizontally) {
        BasicText(label, style = textStyle(T.body, lerpColor(C.textMuted, C.text, maxOf(on, lit)), if (active) FontWeight.SemiBold else FontWeight.Medium, family = T.display),
            maxLines = 1, softWrap = false)
        Spacer(Modifier.height(5.dp))
        Box(Modifier.width(22.dp).height(2.dp).graphicsLayer { alpha = on; scaleX = on }.background(if (focused) C.focus else C.accent, RoundedCornerShape(1.dp)))
    }
}

// ------------------------------------------------------------------------------------------------- vesper

@Composable
private fun VesperPage(st: VcState) {
    val t = Mods.vesperTree()
    if (t == null) { Empty("Vesper's settings aren't loaded."); return }
    Oc.tabs(t).forEach { tab -> tab.sections.forEach { s -> SectionCard(if (tab.sections.size > 1) s.name else null, s.rows, st, t) } }
    val shape = RoundedCornerShape(R.lg)
    Column(Modifier.fillMaxWidth().clip(shape).background(C.surface.copy(alpha = 0.5f), shape).border(1.dp, C.stroke, shape).padding(16.dp),
        verticalArrangement = Arrangement.spacedBy(4.dp)) {
        BasicText("Vesper ${Vesper.version()}", style = textStyle(T.body, C.text, FontWeight.SemiBold))
        BasicText("VesperConfig shows the settings OneConfig keeps for every mod and writes them back through OneConfig, " +
            "so OneConfig's own screen (Classic OneConfig) always shows the same values.", style = textStyle(T.caption, C.textMuted, lineHeight = 1.4f))
    }
}
