package dev.toprak.vesper.ui.create

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.BasicText
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.toprak.vesper.ScreenSwaps
import dev.toprak.vesper.Vesper
import dev.toprak.vesper.ui.Icon
import dev.toprak.vesper.ui.Icons
import dev.toprak.vesper.ui.LineIcon
import dev.toprak.vesper.ui.kit.Choice
import dev.toprak.vesper.ui.kit.FormField
import dev.toprak.vesper.ui.kit.Kind
import dev.toprak.vesper.ui.kit.PI
import dev.toprak.vesper.ui.kit.PageId
import dev.toprak.vesper.ui.kit.PageNav
import dev.toprak.vesper.ui.kit.PageScaffold
import dev.toprak.vesper.ui.kit.Panel
import dev.toprak.vesper.ui.kit.RoundIcon
import dev.toprak.vesper.ui.kit.SectionHeader
import dev.toprak.vesper.ui.kit.Toggle
import dev.toprak.vesper.ui.kit.UnderlineTabs
import dev.toprak.vesper.ui.kit.VButton
import dev.toprak.vesper.ui.kit.VesperPage
import dev.toprak.vesper.ui.textStyle
import net.minecraft.client.gui.screens.worldselection.CreateWorldScreen
import net.minecraft.client.gui.screens.worldselection.EditGameRulesScreen
import net.minecraft.client.gui.screens.worldselection.WorldCreationUiState
import net.minecraft.world.Difficulty
import java.util.WeakHashMap
import java.util.function.Consumer
import dev.toprak.vesper.ui.VesperTokens.Color_ as C
import dev.toprak.vesper.ui.VesperTokens.Space as S
import dev.toprak.vesper.ui.VesperTokens.Type as T

/**
 * Vesper's Create New World: a skin over the game's own [CreateWorldScreen] (the "host"). The host keeps all
 * state ([WorldCreationUiState]) and does the actual creation (its `onCreate`, through the access widener), so
 * every rule of the vanilla flow still applies (name -> folder, hardcore locks, data packs, experiments warning).
 * Sub-screens (game rules, data packs, experiments, preset customisation) are the vanilla ones; they return to the
 * host, whose init is swapped back to this screen by [ScreenSwaps], on the same tab.
 */
class VesperCreateWorldScreen(private val host: CreateWorldScreen) : VesperPage(null, ScreenSwaps.Kind.CREATE) {
    private val ui: WorldCreationUiState = host.uiState
    private var rev by mutableIntStateOf(0)
    private var tab by mutableIntStateOf(lastTab[host] ?: 0)

    init {
        if (listening.put(host, true) == null) ui.addListener(Consumer { current[host]?.let { it.rev++ } })
        current[host] = this
    }

    override fun back() = later { host.popScreen() }

    /** The host's own create: its confirm dialogs (experiments, ...) return to the host, which swaps back here. */
    private fun create() = later { host.onCreate() }

    private fun sub(open: () -> Unit) { lastTab[host] = tab; later(open) }

    private fun gameRules() = sub {
        client.setScreen(EditGameRulesScreen(ui.gameRules.copy(ui.settings.dataConfiguration().enabledFeatures())) { opt ->
            client.setScreen(host); opt.ifPresent { ui.gameRules = it }
        })
    }

    private fun classic() = later { ScreenSwaps.classic(host); client.setScreen(host) }

    override fun removed() { super.removed(); lastTab[host] = tab }

    private val noNav = object : PageNav { override val pages: List<PageId>? = null; override fun open(page: PageId) {} }

    @Composable
    override fun compose() {
        @Suppress("UNUSED_VARIABLE") val r = rev // re-read the host's state whenever it changes
        PageScaffold(
            title = "Create world", active = null, nav = noNav, onBack = ::back,
            toolbar = { compact ->
                UnderlineTabs(listOf("Game", "World", "More"), tab, { tab = it }, compact, id = "create-tab")
                Spacer(Modifier.weight(1f))
                RoundIcon(Icons.appWindow, "Classic create screen", compact, ::classic, id = "create-classic")
            },
        ) { compact ->
            Row(Modifier.fillMaxSize()) {
                Panel(Modifier.weight(1f).fillMaxHeight(), padding = if (compact) S.md else S.xl) {
                    Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState())) {
                        when (tab) {
                            0 -> GameTab(compact)
                            1 -> WorldTab(compact)
                            else -> MoreTab(compact)
                        }
                    }
                }
                Spacer(Modifier.width(if (compact) S.md else S.lg))
                Summary(compact, Modifier.width(if (compact) 250.dp else 320.dp).fillMaxHeight())
            }
        }
    }

    @Composable
    private fun ColumnScope.GameTab(compact: Boolean) {
        @Suppress("UNUSED_VARIABLE") val rr = rev // host state is not observable: re-read on every host change
        FormField("World name", ui.name, { ui.name = it }, hint = if (ui.targetFolder != ui.name) "Saved in the folder “${ui.targetFolder}”" else "Also the folder name in your saves", compact = compact, id = "create-name")
        Spacer(Modifier.height(S.xl))
        val modes = WorldCreationUiState.SelectedGameMode.entries.filter { it != WorldCreationUiState.SelectedGameMode.DEBUG || ui.isDebug }
        Setting("Game mode", ui.gameMode.info.string) {
            @Suppress("UNUSED_VARIABLE") val rl = rev
            Choice(modes.map { it.displayName.string }, modes.indexOf(ui.gameMode), { ui.gameMode = modes[it] }, compact, Modifier.width(if (compact) 300.dp else 380.dp), id = "create-mode")
        }
        val diffs = Difficulty.entries
        Setting("Difficulty", if (ui.isHardcore) "Hardcore worlds are always on Hard." else "How hard mobs hit and how fast you get hungry.") {
            @Suppress("UNUSED_VARIABLE") val rl = rev
            Choice(diffs.map { it.displayName.string }, diffs.indexOf(ui.difficulty), { if (!ui.isHardcore) ui.difficulty = diffs[it] }, compact, Modifier.width(if (compact) 300.dp else 380.dp), id = "create-difficulty")
        }
        Setting("Allow commands", "Cheats like /gamemode and /time. Can't be on in Hardcore.") {
            @Suppress("UNUSED_VARIABLE") val rl = rev
            Toggle(ui.isAllowCommands, { ui.setAllowCommands(it) }, enabled = !ui.isHardcore && !ui.isDebug)
        }
    }

    @Composable
    private fun ColumnScope.WorldTab(compact: Boolean) {
        @Suppress("UNUSED_VARIABLE") val rr = rev // host state is not observable: re-read on every host change
        val types = (ui.normalPresetList + ui.altPresetList.filter { it !in ui.normalPresetList })
        val names = types.map { it.describePreset().string }
        Setting("World type", "Customize opens the game's editor for flat and single-biome worlds.") {
            @Suppress("UNUSED_VARIABLE") val rl = rev
            Row(verticalAlignment = Alignment.CenterVertically) {
                Choice(names, types.indexOf(ui.worldType).coerceAtLeast(0), { ui.worldType = types[it] }, compact, Modifier.width(if (compact) 220.dp else 260.dp), maxSegments = 0, id = "create-type")
                val editor = ui.presetEditor
                if (editor != null) {
                    Spacer(Modifier.width(S.sm))
                    VButton("Customize", { sub { client.setScreen(editor.createEditScreen(host, ui.settings)) } }, Kind.SECONDARY, PI.sliders, compact = true)
                }
            }
        }
        Spacer(Modifier.height(S.sm))
        FormField("Seed", ui.seed, { ui.seed = it }, placeholder = "Leave empty for a random seed", hint = "Numbers or any text: the same seed makes the same world.", compact = compact, id = "create-seed")
        Spacer(Modifier.height(S.lg))
        Setting("Generate structures", "Villages, temples, strongholds and the rest.") {
            @Suppress("UNUSED_VARIABLE") val rl = rev
            Toggle(ui.isGenerateStructures, { ui.isGenerateStructures = it }, enabled = !ui.isDebug)
        }
        Setting("Bonus chest", "A chest with starter items next to the spawn.") {
            @Suppress("UNUSED_VARIABLE") val rl = rev
            Toggle(ui.isBonusChest, { ui.isBonusChest = it }, enabled = !ui.isDebug && !ui.isHardcore)
        }
    }

    @Composable
    private fun ColumnScope.MoreTab(compact: Boolean) {
        @Suppress("UNUSED_VARIABLE") val rr = rev // host state is not observable: re-read on every host change
        SectionHeader("Rules and content")
        Link(PI.flag, "Game rules", "Keep inventory, daylight cycle, mob griefing…", compact) { gameRules() }
        Link(PI.package_, "Data packs", "Add or reorder the world's data packs.", compact) {
            sub { host.openDataPackSelectionScreen(ui.settings.dataConfiguration()) }
        }
        Link(PI.flask, "Experiments", "Features that aren't finished yet.", compact) {
            sub { host.openExperimentsScreen(ui.settings.dataConfiguration()) }
        }
        Spacer(Modifier.height(S.lg))
        SectionHeader("Other")
        Link(Icons.appWindow, "Classic create screen", "The game's own screen, with any buttons other mods add to it.", compact) { classic() }
    }

    @Composable
    private fun Summary(compact: Boolean, modifier: Modifier) {
        @Suppress("UNUSED_VARIABLE") val rr = rev // host state is not observable: re-read on every host change
        Panel(modifier, padding = if (compact) S.md else S.lg) {
            SectionHeader("Summary")
            BasicText(ui.name.ifBlank { "New World" }, style = textStyle(if (compact) T.bodyLg else T.title, C.text, FontWeight.SemiBold, family = T.display), maxLines = 2, overflow = TextOverflow.Ellipsis)
            Spacer(Modifier.height(S.md))
            Fact("Mode", ui.gameMode.displayName.string)
            Fact("Difficulty", ui.difficulty.displayName.string)
            Fact("Type", ui.worldType.describePreset().string)
            Fact("Seed", ui.seed.ifBlank { "Random" })
            Fact("Commands", if (ui.isAllowCommands) "On" else "Off")
            Spacer(Modifier.weight(1f))
            VButton("Create world", ::create, Kind.PRIMARY, Icons.plus, compact, fill = true, id = "create-go")
            Spacer(Modifier.height(S.sm))
            VButton("Cancel", ::back, Kind.SECONDARY, compact = compact, fill = true)
        }
    }

    companion object {
        private val lastTab = WeakHashMap<CreateWorldScreen, Int>()
        private val listening = WeakHashMap<CreateWorldScreen, Boolean>()
        private val current = WeakHashMap<CreateWorldScreen, VesperCreateWorldScreen>()
    }
}

/**
 * A labelled setting row: title + one-line explanation on the left, the control on the right. In a narrow panel (a
 * small or 4:3 window) the control goes under the text instead: side by side, a 300 dp segmented control left the
 * title ~60 dp and cut "Game mode" and every explanation down to a word or two.
 */
@Composable
internal fun Setting(title: String, body: String?, control: @Composable () -> Unit) {
    androidx.compose.foundation.layout.BoxWithConstraints(Modifier.fillMaxWidth()) {
        val stacked = maxWidth < 520.dp
        val text: @Composable (Modifier) -> Unit = { m ->
            Column(m) {
                BasicText(title, style = textStyle(T.body, C.text, FontWeight.Medium, family = T.display))
                if (!body.isNullOrBlank()) BasicText(body, style = textStyle(T.bodySm, C.textMuted), maxLines = if (stacked) 3 else 2, overflow = TextOverflow.Ellipsis)
            }
        }
        if (stacked) Column(Modifier.fillMaxWidth().padding(vertical = 8.dp)) {
            text(Modifier.fillMaxWidth())
            Spacer(Modifier.height(S.sm))
            control()
        } else Row(Modifier.fillMaxWidth().padding(vertical = 10.dp), verticalAlignment = Alignment.CenterVertically) {
            text(Modifier.weight(1f).padding(end = S.lg))
            control()
        }
    }
}

@Composable
private fun Fact(label: String, value: String) {
    Row(Modifier.fillMaxWidth().padding(vertical = 3.dp)) {
        BasicText(label, Modifier.width(92.dp), style = textStyle(T.bodySm, C.textMuted))
        BasicText(value, Modifier.weight(1f), style = textStyle(T.bodySm, C.text, FontWeight.Medium), maxLines = 1, overflow = TextOverflow.Ellipsis)
    }
}

/** A row that opens a deeper screen: icon well, title, line, chevron. */
@Composable
internal fun Link(icon: LineIcon, title: String, body: String, compact: Boolean, onClick: () -> Unit) {
    Row(Modifier.fillMaxWidth().padding(vertical = 6.dp), verticalAlignment = Alignment.CenterVertically) {
        Box(Modifier.padding(end = S.md).background(C.surfaceHover.copy(alpha = 0.5f), androidx.compose.foundation.shape.RoundedCornerShape(10.dp)).padding(8.dp)) {
            Icon(icon, C.text, if (compact) 16.dp else 18.dp)
        }
        Column(Modifier.weight(1f)) {
            BasicText(title, style = textStyle(T.body, C.text, FontWeight.Medium, family = T.display))
            BasicText(body, style = textStyle(T.bodySm, C.textMuted), maxLines = 1, overflow = TextOverflow.Ellipsis)
        }
        VButton("Open", onClick, Kind.SECONDARY, Icons.arrowRight, compact = true)
    }
}
