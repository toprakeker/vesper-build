package dev.toprak.vesper.ui.worlds

import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsFocusedAsState
import androidx.compose.foundation.interaction.collectIsHoveredAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.verticalScroll
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicText
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.FilterQuality
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.layout.boundsInRoot
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.mojang.datafixers.util.Pair
import dev.toprak.vesper.ScreenSwaps
import dev.toprak.vesper.Vesper
import dev.toprak.vesper.dev.Harness
import dev.toprak.vesper.ui.Icons
import dev.toprak.vesper.ui.cheapShadow
import dev.toprak.vesper.ui.glass
import dev.toprak.vesper.ui.kit.Chip
import dev.toprak.vesper.ui.kit.Choice
import dev.toprak.vesper.ui.kit.ConfirmDialog
import dev.toprak.vesper.ui.kit.EmptyState
import dev.toprak.vesper.ui.kit.Kind
import dev.toprak.vesper.ui.kit.PI
import dev.toprak.vesper.ui.kit.PageId
import dev.toprak.vesper.ui.kit.PageScaffold
import dev.toprak.vesper.ui.kit.Panel
import dev.toprak.vesper.ui.kit.RoundIcon
import dev.toprak.vesper.ui.kit.ScrollFades
import dev.toprak.vesper.ui.kit.scrollThumb
import dev.toprak.vesper.ui.kit.SearchField
import dev.toprak.vesper.ui.kit.SectionHeader
import dev.toprak.vesper.ui.kit.VButton
import dev.toprak.vesper.ui.kit.VesperPage
import dev.toprak.vesper.ui.kit.decodeImage
import dev.toprak.vesper.ui.kit.humanBytes
import dev.toprak.vesper.ui.kit.relativeTime
import dev.toprak.vesper.ui.lerpColor
import dev.toprak.vesper.ui.textStyle
import it.unimi.dsi.fastutil.booleans.BooleanConsumer
import net.minecraft.client.gui.components.toasts.SystemToast
import net.minecraft.client.gui.screens.GenericMessageScreen
import net.minecraft.client.gui.screens.Screen
import net.minecraft.client.gui.screens.worldselection.CreateWorldScreen
import net.minecraft.client.gui.screens.worldselection.EditWorldScreen
import net.minecraft.client.gui.screens.worldselection.SelectWorldScreen
import net.minecraft.client.gui.screens.worldselection.WorldCreationContext
import net.minecraft.network.chat.Component
import net.minecraft.util.Util
import net.minecraft.world.item.Items
import net.minecraft.world.level.LevelSettings
import net.minecraft.world.level.storage.LevelResource
import net.minecraft.world.level.storage.LevelSummary
import org.polyfrost.compose.minecraft.mc.McItemIcon
import java.nio.file.Files
import java.nio.file.Path
import java.util.concurrent.Executors
import dev.toprak.vesper.ui.VesperTokens.Color_ as C
import dev.toprak.vesper.ui.VesperTokens.Motion as M
import dev.toprak.vesper.ui.VesperTokens.Radius as R
import dev.toprak.vesper.ui.VesperTokens.Space as S
import dev.toprak.vesper.ui.VesperTokens.Type as T

/** One world on disk; size and icon arrive later from a background thread. */
class WorldItem(val summary: LevelSummary) {
    val id: String = summary.levelId
    // names may carry § colour codes (servers' world downloads): shown plain
    val name: String = (net.minecraft.ChatFormatting.stripFormatting(summary.levelName) ?: summary.levelName).ifBlank { id }
    val lastPlayed: Long = summary.lastPlayed
    val mode: String = if (summary.isHardcore) "Hardcore" else Component.translatable("gameMode." + summary.gameMode.getName()).string
    val version: String = runCatching { summary.worldVersionName.string }.getOrDefault("")
    val cheats: Boolean = summary.hasCommands()
    val difficulty: String = runCatching { summary.settings.difficulty().displayName.string }.getOrDefault("")
    /** The game's own line under a world (locked, newer version, needs conversion...) when it can't simply be played. */
    val warning: String? = if (summary.primaryActionActive() && !summary.isLocked && summary.isCompatible) null else runCatching { summary.info.string }.getOrNull()
    var size by mutableLongStateOf(-1L)
    var icon by mutableStateOf<ImageBitmap?>(null)
}

private enum class Sort(val label: String) { RECENT("Recent"), NAME("Name"), SIZE("Size") }

private sealed interface Load {
    data object Loading : Load
    data class Ready(val items: List<WorldItem>) : Load
    data class Failed(val why: String) : Load
}

/**
 * The Vesper world list (replaces vanilla Select World). Reads the same saves through the game's
 * LevelStorageSource; every action uses the game's own code path (open, edit screen, backup, delete,
 * re-create), so nothing about the save format is ours.
 */
class VesperWorldsScreen(parent: Screen?) : VesperPage(parent, ScreenSwaps.Kind.WORLDS) {
    private var load by mutableStateOf<Load>(Load.Loading)
    private var selected by mutableStateOf<String?>(null)
    private var confirmDelete by mutableStateOf<WorldItem?>(null)

    init {
        dismissOverlay = { if (confirmDelete != null) { confirmDelete = null; true } else false }
    }

    override fun init() {
        super.init()
        if (load is Load.Loading) reload()
    }

    fun reload() {
        load = Load.Loading
        val src = client.levelSource
        runCatching {
            val cands = src.findLevelCandidates()
            if (cands.isEmpty) { load = Load.Ready(emptyList()); return }
            src.loadLevelSummaries(cands).whenCompleteAsync({ list, err ->
                if (err != null) { load = Load.Failed(err.message ?: err.toString()); Vesper.log.warn("Couldn't read worlds", err); return@whenCompleteAsync }
                val items = list.map { WorldItem(it) }
                load = Load.Ready(items)
                if (selected == null || items.none { it.id == selected }) selected = items.firstOrNull()?.id
                Harness.worldsLoaded(items.size)
                // size + icon off the client thread
                io.execute {
                    for (w in items) {
                        val bytes = runCatching { w.summary.icon?.takeIf { Files.isRegularFile(it) }?.let { Files.readAllBytes(it) } }.getOrNull()
                        val img = bytes?.let { decodeImage(it) }
                        val size = folderSize(src.getLevelPath(w.id))
                        client.execute { w.icon = img; w.size = size }
                    }
                }
            }, client)
        }.onFailure { load = Load.Failed(it.message ?: it.toString()); Vesper.log.warn("Couldn't list worlds", it) }
    }

    // ---- actions (all through the game's own flows)

    fun play(w: WorldItem) {
        if (!w.summary.primaryActionActive()) return
        later {
            client.setScreenAndShow(GenericMessageScreen(Component.translatable("selectWorld.data_read")))
            client.createWorldOpenFlows().openWorld(w.id) { client.setScreen(VesperWorldsScreen(parent)) }
        }
    }

    fun create() = later { CreateWorldScreen.openFresh(client) { client.setScreen(VesperWorldsScreen(parent)) } }

    fun edit(w: WorldItem) = later {
        val access = try { client.levelSource.validateAndCreateAccess(w.id) } catch (e: Exception) {
            Vesper.log.warn("Couldn't open world {} for editing", w.id, e); SystemToast.onWorldAccessFailure(client, w.id); return@later
        }
        val screen = try {
            EditWorldScreen.create(client, access, BooleanConsumer { _ -> access.safeClose(); client.setScreen(VesperWorldsScreen(parent)) })
        } catch (e: Exception) {
            access.safeClose(); SystemToast.onWorldAccessFailure(client, w.id); return@later
        }
        client.setScreen(screen)
    }

    fun backup(w: WorldItem) = later {
        runCatching { client.levelSource.createAccess(w.id).use { EditWorldScreen.makeBackupAndShowToast(it) } }
            .onFailure { SystemToast.onWorldAccessFailure(client, w.id) }
    }

    fun openFolder(w: WorldItem?) = later {
        val p = if (w != null) client.levelSource.getLevelPath(w.id) else client.levelSource.baseDir
        Util.getPlatform().openPath(p)
    }

    fun recreate(w: WorldItem) = later {
        client.setScreenAndShow(GenericMessageScreen(Component.translatable("selectWorld.data_read")))
        try {
            client.levelSource.validateAndCreateAccess(w.id).use { access ->
                val pair: Pair<LevelSettings, WorldCreationContext> = client.createWorldOpenFlows().recreateWorldData(access)
                val ctx = pair.second
                val dir = CreateWorldScreen.createTempDataPackDirFromExistingWorld(access.getLevelPath(LevelResource.DATAPACK_DIR), client)
                ctx.validate()
                client.setScreen(CreateWorldScreen.createFromExisting(client, { client.setScreen(VesperWorldsScreen(parent)) }, pair.first, ctx, dir))
            }
        } catch (e: Exception) {
            Vesper.log.warn("Couldn't re-create world {}", w.id, e)
            SystemToast.add(client.toastManager, SystemToast.SystemToastId.WORLD_ACCESS_FAILURE,
                Component.translatable("selectWorld.recreate.error.title"), Component.translatable("selectWorld.recreate.error.text"))
            client.setScreen(VesperWorldsScreen(parent))
        }
    }

    fun delete(w: WorldItem) {
        confirmDelete = null
        later {
            runCatching { client.levelSource.createAccess(w.id).use { it.deleteLevel() } }
                .onFailure { Vesper.log.warn("Couldn't delete world {}", w.id, it); SystemToast.onWorldDeleteFailure(client, w.id) }
            if (selected == w.id) selected = null
            reload()
        }
    }

    fun classic() = go { ScreenSwaps.classic(SelectWorldScreen(ScreenSwaps.parentOr(parent))) }

    @Composable
    override fun compose() {
        var query by remember { mutableStateOf("") }
        var sort by remember { mutableStateOf(Sort.RECENT) }
        val l = load
        PageScaffold(
            title = "Worlds", active = PageId.WORLDS, nav = pageNav, onBack = ::back,
            toolbar = { compact ->
                SearchField(query, { query = it }, "Search worlds", compact, Modifier.weight(1f), id = "worlds-search")
                Spacer(Modifier.width(S.md))
                Choice(Sort.entries.map { it.label }, sort.ordinal, { sort = Sort.entries[it] }, compact, Modifier.width(if (compact) 200.dp else 240.dp), id = "worlds-sort")
                Spacer(Modifier.width(S.md))
                VButton("Create world", ::create, Kind.PRIMARY, Icons.plus, compact, id = "worlds-create")
                Spacer(Modifier.width(S.xs))
                RoundIcon(PI.folder, "Open saves folder", compact, { openFolder(null) })
                RoundIcon(Icons.refresh, "Reload", compact, ::reload)
                RoundIcon(Icons.appWindow, "Classic world list", compact, ::classic, id = "worlds-classic")
            },
            overlay = {
                confirmDelete?.let { w ->
                    ConfirmDialog(
                        "Delete “${w.name}”?",
                        "The world folder “${w.id}” is removed from disk for good. Make a backup first if you might want it back.",
                        "Delete forever", danger = true, onConfirm = { delete(w) }, onDismiss = { confirmDelete = null },
                    )
                }
            },
        ) { compact ->
            when (l) {
                is Load.Loading -> Panel(Modifier.fillMaxSize()) { EmptyState(Icons.clock, "Reading worlds…", "Looking through your saves folder.") }
                is Load.Failed -> Panel(Modifier.fillMaxSize()) {
                    EmptyState(Icons.info, "Couldn't read your worlds", l.why) { VButton("Classic world list", ::classic, Kind.SECONDARY, Icons.appWindow) }
                }
                is Load.Ready -> {
                    val shown = l.items.filter { query.isBlank() || it.name.contains(query, true) || it.id.contains(query, true) }.let { xs ->
                        when (sort) {
                            Sort.RECENT -> xs.sortedByDescending { it.lastPlayed }
                            Sort.NAME -> xs.sortedBy { it.name.lowercase() }
                            Sort.SIZE -> xs.sortedByDescending { it.size }
                        }
                    }
                    if (l.items.isEmpty()) {
                        Panel(Modifier.fillMaxSize()) {
                            EmptyState(PI.map, "No worlds yet", "Create one to start playing. Worlds you make here also show up in the classic list.") {
                                VButton("Create world", ::create, Kind.PRIMARY, Icons.plus)
                            }
                        }
                    } else Row(Modifier.fillMaxSize()) {
                        Panel(Modifier.weight(1f).fillMaxHeight(), padding = if (compact) S.sm else S.md) {
                            SectionHeader("${shown.size} of ${l.items.size} worlds", Modifier.padding(horizontal = S.sm))
                            if (shown.isEmpty()) EmptyState(PI.search, "No match", "No world name contains “$query”.")
                            val listState = androidx.compose.foundation.lazy.rememberLazyListState()
                            Box(Modifier.fillMaxSize()) {
                            LazyColumn(Modifier.fillMaxSize().scrollThumb(listState), state = listState, verticalArrangement = Arrangement.spacedBy(if (compact) 6.dp else 8.dp)) {
                                items(shown, key = { it.id }) { w ->
                                    WorldCard(w, w.id == selected, compact, { selected = w.id }, { play(w) })
                                }
                            }
                                ScrollFades(listState)
                            }
                        }
                        Spacer(Modifier.width(if (compact) S.md else S.lg))
                        val sel = l.items.firstOrNull { it.id == selected }
                        Detail(sel, compact, Modifier.width(if (compact) 260.dp else 340.dp).fillMaxHeight())
                    }
                }
            }
        }
    }

    @Composable
    private fun Detail(w: WorldItem?, compact: Boolean, modifier: Modifier) {
        Panel(modifier, padding = if (compact) S.md else S.lg) {
            if (w == null) { EmptyState(PI.map, "Pick a world", "Its details and actions show up here."); return@Panel }
            // the facts scroll, the actions never do: at 854x480 the old single column pushed Edit/Backup half out of
            // the panel and Folder, Re-create and Delete out of reach
            Column(Modifier.weight(1f).fillMaxWidth().verticalScroll(androidx.compose.foundation.rememberScrollState())) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    WorldIcon(w, if (compact) 48.dp else 72.dp)
                    Spacer(Modifier.width(S.md))
                    Column(Modifier.weight(1f)) {
                        BasicText(w.name, style = textStyle(if (compact) T.bodyLg else T.title, C.text, FontWeight.SemiBold, family = T.display), maxLines = 2, overflow = TextOverflow.Ellipsis)
                        if (w.id != w.name) BasicText("Folder: ${w.id}", style = textStyle(T.caption, C.textMuted), maxLines = 1, overflow = TextOverflow.Ellipsis)
                    }
                }
                Spacer(Modifier.height(if (compact) S.sm else S.lg))
                InfoLine("Mode", w.mode)
                InfoLine("Commands", if (w.cheats) "Allowed" else "Off")
                if (w.difficulty.isNotBlank()) InfoLine("Difficulty", w.difficulty)
                InfoLine("Last played", relativeTime(w.lastPlayed))
                if (w.version.isNotBlank()) InfoLine("Version", w.version)
                InfoLine("Size on disk", humanBytes(w.size))
                if (w.warning != null) {
                    Spacer(Modifier.height(S.sm))
                    BasicText(w.warning, style = textStyle(T.bodySm, C.warn), maxLines = 3)
                }
            }
            Spacer(Modifier.height(S.sm))
            VButton("Play", { play(w) }, Kind.PRIMARY, Icons.playSolid, compact, enabled = w.summary.primaryActionActive(), fill = true, id = "world-play")
            Spacer(Modifier.height(S.sm))
            Row(horizontalArrangement = Arrangement.spacedBy(S.sm)) {
                VButton("Edit", { edit(w) }, Kind.SECONDARY, PI.pencil, compact = true, modifier = Modifier.weight(1f), enabled = w.summary.canEdit(), id = "world-edit")
                VButton("Backup", { backup(w) }, Kind.SECONDARY, PI.archive, compact = true, modifier = Modifier.weight(1f), id = "world-backup")
            }
            Spacer(Modifier.height(S.sm))
            Row(horizontalArrangement = Arrangement.spacedBy(S.sm)) {
                VButton("Folder", { openFolder(w) }, Kind.SECONDARY, PI.folder, compact = true, modifier = Modifier.weight(1f))
                VButton("Re-create", { recreate(w) }, Kind.SECONDARY, PI.rotate, compact = true, modifier = Modifier.weight(1f), enabled = w.summary.canRecreate())
            }
            Spacer(Modifier.height(S.sm))
            VButton("Delete…", { confirmDelete = w }, Kind.DANGER, PI.trash, compact = true, fill = true, enabled = w.summary.canDelete(), id = "world-delete")
        }
    }
}

@Composable
private fun InfoLine(label: String, value: String) {
    Row(Modifier.fillMaxWidth().padding(vertical = 3.dp)) {
        BasicText(label, Modifier.width(96.dp), style = textStyle(T.bodySm, C.textMuted))
        BasicText(value, Modifier.weight(1f), style = textStyle(T.bodySm, C.text, FontWeight.Medium, tabular = true), maxLines = 1, overflow = TextOverflow.Ellipsis)
    }
}

@Composable
private fun WorldIcon(w: WorldItem, size: Dp) {
    val shape = RoundedCornerShape(R.md + 2.dp)
    Box(
        Modifier.size(size).clip(shape)
            .background(Brush.linearGradient(listOf(Color(0xFF2A3B2E), Color(0xFF141A2B))), shape)
            .border(1.dp, C.rim, shape),
        contentAlignment = Alignment.Center,
    ) {
        val img = w.icon
        if (img != null) Image(img, null, Modifier.fillMaxSize(), contentScale = ContentScale.Crop, filterQuality = FilterQuality.None)
        else McItemIcon(Items.GRASS_BLOCK, Modifier, size * 0.55f, 1f)
    }
}

/** A world row: icon, name, mode + last played, chips; selected = 2 dp accent rim; double click plays. */
@Composable
private fun WorldCard(w: WorldItem, selected: Boolean, compact: Boolean, onSelect: () -> Unit, onPlay: () -> Unit) {
    val source = remember { MutableInteractionSource() }
    val hovered by source.collectIsHoveredAsState()
    val focused by source.collectIsFocusedAsState()
    val lit by animateFloatAsState(if (hovered || focused) 1f else 0f, M.hover())
    var lastClick by remember { mutableLongStateOf(0L) }
    val shape = RoundedCornerShape(R.lg)
    val density = LocalDensity.current.density
    Row(
        Modifier.fillMaxWidth()
            .onGloballyPositioned { Harness.cardBounds("world-${w.id}", it.boundsInRoot(), density) }
            .clip(shape)
            .background(lerpColor(Color.White.copy(alpha = if (selected) 0.08f else 0.03f), Color.White.copy(alpha = 0.10f), lit), shape)
            .border(if (selected || focused) 2.dp else 1.dp, if (focused) C.focus else if (selected) C.accentHover else C.rim, shape)
            .clickable(interactionSource = source, indication = null) {
                val now = System.currentTimeMillis()
                if (selected && now - lastClick < 400) onPlay() else onSelect()
                lastClick = now
            }
            .padding(if (compact) 8.dp else 10.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        WorldIcon(w, if (compact) 44.dp else 52.dp)
        Spacer(Modifier.width(if (compact) S.md else 14.dp))
        Column(Modifier.weight(1f)) {
            BasicText(w.name, style = textStyle(if (compact) T.body else 15.sp, C.text, FontWeight.SemiBold, family = T.display), maxLines = 1, overflow = TextOverflow.Ellipsis)
            Spacer(Modifier.height(2.dp))
            BasicText("${w.mode} · ${relativeTime(w.lastPlayed)}", style = textStyle(T.bodySm, C.textMuted, tabular = true), maxLines = 1, overflow = TextOverflow.Ellipsis)
        }
        if (!compact || w.warning == null) {
            Row(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalAlignment = Alignment.CenterVertically) {
                if (w.warning != null) Chip("Needs attention", C.warn, C.warn)
                if (w.version.isNotBlank() && !compact) Chip(w.version)
                Chip(humanBytes(w.size))
            }
        }
    }
}

private val io = Executors.newSingleThreadExecutor { r -> Thread(r, "Vesper worlds").apply { isDaemon = true; priority = Thread.MIN_PRIORITY } }

private fun folderSize(p: Path): Long = runCatching {
    Files.walk(p).use { s -> s.filter { Files.isRegularFile(it) }.mapToLong { runCatching { Files.size(it) }.getOrDefault(0L) }.sum() }
}.getOrDefault(-1L)
