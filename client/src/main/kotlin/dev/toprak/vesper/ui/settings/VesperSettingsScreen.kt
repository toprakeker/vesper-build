package dev.toprak.vesper.ui.settings

import androidx.compose.animation.core.animateFloatAsState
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
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicText
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.boundsInRoot
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.toprak.vesper.ScreenSwaps
import dev.toprak.vesper.Vesper
import dev.toprak.vesper.VesperConfig
import dev.toprak.vesper.dev.Harness
import dev.toprak.vesper.ui.Icon
import dev.toprak.vesper.ui.Icons
import dev.toprak.vesper.ui.LineIcon
import dev.toprak.vesper.ui.kit.Choice
import dev.toprak.vesper.ui.kit.EmptyState
import dev.toprak.vesper.ui.kit.ForgetOnDispose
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
import dev.toprak.vesper.ui.kit.SliderBar
import dev.toprak.vesper.ui.kit.Toggle
import dev.toprak.vesper.ui.kit.VButton
import dev.toprak.vesper.ui.kit.VesperPage
import dev.toprak.vesper.ui.lerpColor
import dev.toprak.vesper.ui.textStyle
import net.minecraft.client.OptionInstance
import net.minecraft.client.Options
import net.minecraft.client.gui.components.AbstractButton
import net.minecraft.client.gui.components.AbstractWidget
import net.minecraft.client.gui.screens.Screen
import net.minecraft.client.gui.screens.options.OptionsScreen
import net.minecraft.client.input.KeyEvent
import net.minecraft.network.chat.Component
import net.minecraft.network.chat.contents.TranslatableContents
import net.minecraft.sounds.SoundSource
import net.minecraft.world.entity.player.PlayerModelPart
import net.fabricmc.fabric.api.client.screen.v1.Screens
import java.util.function.Function
import kotlin.math.roundToInt
import kotlin.reflect.KMutableProperty0
import dev.toprak.vesper.ui.VesperTokens.Color_ as C
import dev.toprak.vesper.ui.VesperTokens.Motion as M
import dev.toprak.vesper.ui.VesperTokens.Radius as R
import dev.toprak.vesper.ui.VesperTokens.Space as S
import dev.toprak.vesper.ui.VesperTokens.Type as T

/** One row of a settings section. */
private sealed interface Item {
    val title: String
    /** A game option drawn with Vesper's controls (toggle, slider or choice picked from its value set). */
    class Opt(val o: OptionInstance<*>) : Item { override val title: String get() = o.caption.string }
    /** A custom on/off (Vesper's own switches, skin layers). */
    class Flag(override val title: String, val body: String?, val get: () -> Boolean, val set: (Boolean) -> Unit) : Item
    /** Opens a deeper screen (vanilla or another mod's), never ours: complex lists stay the game's. */
    class Link(override val title: String, val body: String, val icon: LineIcon, val action: () -> Unit) : Item
    class Note(override val title: String, val body: String) : Item
    /** A 0..max number slider on a Vesper config field. */
    class Num(override val title: String, val body: String?, val max: Float, val unit: String, val get: () -> Float, val set: (Float) -> Unit) : Item
    /** A pick-one on a Vesper config field (index). */
    class Pick(override val title: String, val body: String?, val labels: List<String>, val get: () -> Int, val set: (Int) -> Unit) : Item
}

private class Section(val id: String, val title: String, val icon: LineIcon, val items: List<Item>)

/**
 * The Vesper settings hub (replaces vanilla Options). Every game option is the game's own [OptionInstance]: the hub
 * only draws it (switch, slider or choice, chosen from the option's value set) and writes through `set` / the
 * option's own value setter, so side effects (fullscreen, GUI scale, sound device) are exactly the game's. Complex
 * screens (key binds, language list, resource packs, video extras) open the vanilla screen, reached by pressing the
 * matching button of a real, hidden OptionsScreen: mods that replace those (Sodium's video page, Controlling...) keep
 * working, buttons other mods add to Options show up under "Other", and Done comes back here.
 */
class VesperSettingsScreen(parent: Screen?) : VesperPage(parent, ScreenSwaps.Kind.SETTINGS) {
    private val gameOptions: Options = client.options
    /** Bumped on every value write: rows read it, so they redraw with the game's current value. */
    private var rev by mutableIntStateOf(0)
    /** Bumped when the section list itself must be rebuilt (screen (re)initialised: packs, language, mods' buttons). */
    private var structure by mutableIntStateOf(0)
    private var section by mutableStateOf(lastSection)
    /** A real vanilla OptionsScreen, initialised off-screen: its buttons (vanilla + other mods') are the deep links. */
    private var hidden: OptionsScreen? = null
    private var hiddenButtons: List<AbstractWidget> = emptyList()

    override fun init() {
        super.init()
        discover()
        structure++
        Harness.settingsOpened(this)
    }

    override fun removed() {
        super.removed()
        lastSection = section
        runCatching { gameOptions.save() }
    }

    private fun discover() {
        runCatching {
            val o = ScreenSwaps.classic(OptionsScreen(ScreenSwaps.parentOr(parent), gameOptions))
            o.init(width.coerceAtLeast(320), height.coerceAtLeast(240))
            ScreenSwaps.unclassic(o) // coming back to it (Done in a sub-screen) must land here again
            hidden = o
            hiddenButtons = Screens.getButtons(o).toList()
        }.onFailure { Vesper.log.warn("Couldn't read the vanilla Options screen's buttons", it) }
    }

    private fun keyOf(w: AbstractWidget): String? = (w.message.contents as? TranslatableContents)?.key

    /**
     * The mod that added a button to Options, from the widget's package (gg.essential.* -> Essential). Labels some mods
     * draw themselves come through as an empty string or a raw key ("<essential_settings>"): those rows read
     * "Icon button" / "<essential_settings>" in 0.5.3.
     */
    private fun ownerOf(w: AbstractWidget): String? = runCatching {
        val parts = w.javaClass.name.lowercase().split('.', '$').toSet()
        net.fabricmc.loader.api.FabricLoader.getInstance().allMods.map { it.metadata }
            .filter { it.id.length >= 4 && it.id !in setOf("minecraft", "java", "fabricloader", "fabric-api") }
            .firstOrNull { m -> m.id.replace('-', '_') in parts || m.id.replace("-", "") in parts }?.name
    }.getOrNull()

    private fun otherLabel(w: AbstractWidget): String {
        val raw = w.message.string.trim()
        val unreadable = raw.isEmpty() || (raw.startsWith("<") && raw.endsWith(">"))
        if (!unreadable) return raw
        return ownerOf(w)?.let { "$it settings" } ?: "Button from another mod"
    }

    private fun isDifficultyButton(w: AbstractWidget): Boolean = client.level != null &&
        (keyOf(w) == "narrator.button.difficulty_lock" || (w as? net.minecraft.client.gui.components.CycleButton<*>)?.value is net.minecraft.world.Difficulty)

    /** Presses the hidden OptionsScreen's button with [key] (or opens the classic screen if there is none). */
    private fun pressVanilla(key: String) {
        val b = hiddenButtons.firstOrNull { keyOf(it) == key } as? AbstractButton
        if (b == null) { classic(); return }
        lastSection = section
        later { b.onPress(KeyEvent(257, 0, 0)) }
    }

    fun classic() { lastSection = section; go { ScreenSwaps.classic(OptionsScreen(ScreenSwaps.parentOr(parent), gameOptions)) } }

    private val vanillaKeys = setOf(
        "options.video", "options.controls", "options.language", "options.chat", "options.skinCustomisation", "options.sounds",
        "options.accessibility", "options.resourcepack", "options.online", "options.telemetry", "options.credits_and_attribution",
        "gui.done", "options.fov", "options.difficulty",
    )

    private fun opts(vararg o: OptionInstance<*>) = o.map { Item.Opt(it) }

    private fun sections(): List<Section> {
        val o = gameOptions
        // the in-world difficulty button (its key is the generic "%s: %s") and its lock live in the World section now;
        // under Other they read "Difficulty: Peaceful · Added by another mod" with an Open button that cycled it
        val other = hiddenButtons.filter { it is AbstractButton && it.visible && keyOf(it) !in vanillaKeys && !isDifficultyButton(it) }
        return worldSection() + listOf(
            Section("video", "Video", PI.monitor, opts(
                o.graphicsPreset(), o.renderDistance(), o.simulationDistance(), o.framerateLimit(), o.enableVsync(), o.fullscreen(),
                o.guiScale(), o.gamma(), o.fov(), o.bobView(), o.cloudStatus(), o.particles(), o.entityShadows(), o.entityDistanceScaling(),
                o.attackIndicator(), o.ambientOcclusion(), o.biomeBlendRadius(), o.inactivityFpsLimit(),
            ) + Item.Link("More video settings", "Mipmaps, filtering, chunk updates and anything a renderer mod adds.", PI.eye) { pressVanilla("options.video") }),
            Section("audio", "Audio", Icons.volume,
                SoundSource.entries.map { Item.Opt(o.getSoundSourceOptionInstance(it)) } + opts(
                    o.soundDevice(), o.showSubtitles(), o.directionalAudio(), o.musicFrequency(), o.musicToast(),
                ) + Item.Link("Classic Music & Sounds", "The game's own sound screen.", Icons.appWindow) { pressVanilla("options.sounds") }),
            Section("controls", "Controls", PI.keyboard, listOf<Item>(
                Item.Link("Key binds and mouse", "Rebind keys, mouse settings (the game's screen, or the one a controls mod puts there).", PI.keyboard) { pressVanilla("options.controls") },
            ) + opts(
                o.sensitivity(), o.invertMouseY(), o.invertMouseX(), o.mouseWheelSensitivity(), o.discreteMouseScroll(), o.rawMouseInput(),
                o.autoJump(), o.toggleCrouch(), o.toggleSprint(), o.toggleAttack(), o.toggleUse(), o.sprintWindow(), o.operatorItemsTab(),
            )),
            Section("chat", "Chat", PI.message, opts(
                o.chatVisibility(), o.chatColors(), o.chatLinks(), o.chatLinksPrompt(), o.chatOpacity(), o.textBackgroundOpacity(),
                o.chatScale(), o.chatLineSpacing(), o.chatWidth(), o.chatHeightFocused(), o.chatHeightUnfocused(), o.chatDelay(),
                o.autoSuggestions(), o.hideMatchedNames(), o.reducedDebugInfo(), o.onlyShowSecureChat(), o.saveChatDrafts(),
            )),
            Section("skin", "Skin", PI.shirt,
                PlayerModelPart.entries.map { part -> Item.Flag(part.getName().string, null, { o.isModelPartEnabled(part) }, { o.setModelPart(part, it) }) } +
                    opts(o.mainHand())),
            Section("accessibility", "Accessibility", PI.accessibility, opts(
                o.narrator(), o.showSubtitles(), o.highContrast(), o.highContrastBlockOutline(), o.menuBackgroundBlurriness(),
                o.textBackgroundOpacity(), o.backgroundForChatOnly(), o.notificationDisplayTime(), o.screenEffectScale(), o.fovEffectScale(),
                o.darknessEffectScale(), o.damageTiltStrength(), o.glintSpeed(), o.glintStrength(), o.hideLightningFlash(),
                o.darkMojangStudiosBackground(), o.panoramaSpeed(), o.hideSplashTexts(), o.narratorHotkey(), o.rotateWithMinecart(),
            ) + Item.Link("Classic accessibility", "The game's own accessibility screen.", Icons.appWindow) { pressVanilla("options.accessibility") }),
            Section("language", "Language", PI.languages, listOf<Item>(
                Item.Note("Current language", runCatching { client.languageManager.getLanguage(client.languageManager.selected)?.toComponent()?.string }.getOrNull() ?: client.languageManager.selected),
                Item.Link("Choose language", "The full list; the game reloads its text after a change.", PI.languages) { pressVanilla("options.language") },
            ) + opts(o.forceUnicodeFont(), o.japaneseGlyphVariants())),
            Section("packs", "Resource packs", PI.layers, listOf<Item>(
                Item.Note("Active packs", runCatching {
                    client.resourcePackRepository.selectedPacks.toList().filter { !it.isFixedPosition }.reversed().joinToString(", ") { it.title.string }.ifBlank { "None (default look)" }
                }.getOrDefault("–")),
                Item.Link("Manage resource packs", "Turn packs on and off, change their order, open the folder.", PI.layers) { pressVanilla("options.resourcepack") },
            )),
            Section("online", "Online", Icons.globe, opts(o.realmsNotifications(), o.allowServerListing()) + listOf(
                Item.Link("Classic online options", "Including the telemetry details screen.", Icons.appWindow) { pressVanilla("options.online") },
            )),
            Section("motion", "Motion blur", PI.eye, motionBlurItems()),
            // the two links first: under 13 switches they sat below the fold, where nobody found VesperConfig
            Section("vesper", "Vesper", PI.sparkle, listOf(
                Item.Link("Mod settings (VesperConfig)", "Every mod's options, HUD editor, keybinds and profiles. ${dev.toprak.vesper.vconfig.OcHooks.keyName()} opens it anywhere.", Icons.puzzle) {
                    lastSection = section; later { dev.toprak.vesper.vconfig.VcScreen.open(parent = this) }
                },
                Item.Link("Accounts", "Switch the signed-in account.", Icons.users) {
                    lastSection = section; later { dev.toprak.vesper.account.AccountsScreen.open(this) }
                },
            ) + vesperFlags() + Item.Note("Vesper ${Vesper.version()}", "Fabric 1.21.11")),
            Section("other", "Other", PI.grid,
                other.map { w -> Item.Link(otherLabel(w), "Added by ${ownerOf(w) ?: "another mod"}", Icons.puzzle) { (w as AbstractButton).let { b -> lastSection = section; later { b.onPress(KeyEvent(257, 0, 0)) } } } } +
                    listOf(
                        Item.Link("Classic options", "The game's own Options screen, with every button mods add to it.", Icons.appWindow) { classic() },
                        Item.Link("Credits & attribution", "Who made the game.", Icons.info) { pressVanilla("options.credits_and_attribution") },
                    )),
        )
    }

    /**
     * In a world: the world's difficulty (and its lock), which vanilla's in-world Options screen has at the top. 0.5.3
     * left both out (its key was filtered from "Other" as covered), so the hub opened from the pause menu had no way
     * to change difficulty except Classic options.
     */
    private fun worldSection(): List<Section> {
        val level = client.level ?: return emptyList()
        val data = level.levelData
        val diffs = net.minecraft.world.Difficulty.entries
        val local = client.isLocalServer
        val editable = local && !data.isHardcore && !data.isDifficultyLocked
        val note = when {
            data.isHardcore -> "Hardcore worlds are always on Hard."
            data.isDifficultyLocked -> "Locked for this world."
            !local -> "Set by the server."
            else -> "How hard mobs hit and how fast you get hungry."
        }
        val items = mutableListOf<Item>(Item.Pick("Difficulty", note, diffs.map { it.displayName.string }, { diffs.indexOf(level.difficulty) }, set@{ i ->
            if (!editable) return@set
            val d = diffs[i]
            client.connection?.send(net.minecraft.network.protocol.game.ServerboundChangeDifficultyPacket(d))
            // shown at once; the server's answer sets the same value again
            runCatching { (data as net.minecraft.client.multiplayer.ClientLevel.ClientLevelData).setDifficulty(d) }
        }))
        if (editable) items += Item.Link("Lock difficulty", "Keeps this world on its current difficulty for good.", dev.toprak.vesper.vconfig.VcIcons.lock) {
            lastSection = section
            later {
                client.setScreen(net.minecraft.client.gui.screens.ConfirmScreen({ ok ->
                    if (ok) client.connection?.send(net.minecraft.network.protocol.game.ServerboundLockDifficultyPacket(true))
                    client.setScreen(this)
                }, Component.translatable("difficulty.lock.title"), Component.translatable("difficulty.lock.question", level.difficulty.displayName)))
            }
        }
        return listOf(Section("world", "World", PI.map, items))
    }

    private fun motionBlurItems(): List<Item> {
        fun save() { runCatching { VesperConfig.save() } }
        val pb = dev.toprak.vesper.blur.MotionBlur.polyBlurActive()
        return listOfNotNull(
            if (pb) Item.Note("PolyBlur is on", "PolyBlur draws motion blur already, so Vesper's stays off (no double blur).") else null,
            Item.Flag("Motion blur", "Blur the world while you move and turn.", { VesperConfig.motionBlur }, { VesperConfig.motionBlur = it; save() }),
            Item.Num("Strength", "Same look at 60 and 240 FPS.", 100f, "%", { VesperConfig.motionBlurStrength }, { VesperConfig.motionBlurStrength = it; save() }),
            Item.Pick("Mode", "Frame blend: a short trail. Camera motion: a blur along the way you turn.", listOf("Frame blend", "Camera motion"),
                { VesperConfig.motionBlurMode }, { VesperConfig.motionBlurMode = it; save() }),
            Item.Pick("When", null, listOf("Always", "While turning"), { VesperConfig.motionBlurWhen }, { VesperConfig.motionBlurWhen = it; save() }),
            Item.Flag("Keep the hand sharp", "Whatever doesn't move on screen stays unblurred.", { VesperConfig.motionBlurSharpHand }, { VesperConfig.motionBlurSharpHand = it; save() }),
            Item.Flag("Blur behind menus", "Off = the world is sharp under inventories, chests and menus.", { VesperConfig.motionBlurInMenus }, { VesperConfig.motionBlurInMenus = it; save() }),
        )
    }

    private fun vesperFlags(): List<Item> {
        fun f(title: String, body: String, p: KMutableProperty0<Boolean>) = Item.Flag(title, body, { p.get() }, { p.set(it); runCatching { VesperConfig.save() } })
        return listOf(
            f("Vesper main menu", "Off = the game's title screen.", VesperConfig::mainMenu),
            f("Always use Vesper main menu", "Wins over another mod's main menu; that one stays under Other menu.", VesperConfig::alwaysVesperMenu),
            f("Vesper pause menu", "Off = the game's Game Menu.", VesperConfig::pauseMenu),
            f("Vesper worlds screen", "Off = the game's Select World.", VesperConfig::worldsScreen),
            f("Vesper create world", "Off = the game's Create New World.", VesperConfig::createWorldScreen),
            f("Vesper servers screen", "Off = the game's Multiplayer screen.", VesperConfig::serversScreen),
            f("Vesper settings", "Off = the game's Options (takes effect next time).", VesperConfig::settingsScreen),
            f("Step aside for Poly+", "Let Poly+'s own menu and pause screen win when it is on.", VesperConfig::deferToPolyPlus),
            f("Player on the menu", "Your own model in the middle of the main menu.", VesperConfig::playerModel),
            f("Music widget", "What your system is playing; hidden when nothing plays.", VesperConfig::musicWidget),
            f("Live server status", "Ping Toprak Network while the menu is open.", VesperConfig::livePing),
            f("Panorama parallax", "The background drifts a little with the mouse.", VesperConfig::parallax),
            f("Blur the background", "Soften the panorama behind the main menu.", VesperConfig::backgroundBlur),
            f("Reduce motion", "Short fades instead of springs and slides.", VesperConfig::reducedMotion),
        )
    }

    @Composable
    override fun compose() {
        var query by remember { mutableStateOf("") }
        // built once per (re)init, NOT per value change: 0.5.0 rebuilt every Item on each write and keyed the list
        // rows by the Item's identity, so every slider step re-created the row under the pointer and killed the drag
        val all = remember(structure) { sections() }
        val current = all.firstOrNull { it.id == section } ?: all.first()
        PageScaffold(
            title = "Settings", active = PageId.SETTINGS, nav = pageNav, onBack = ::back,
            toolbar = { compact ->
                SearchField(query, { query = it }, "Search settings", compact, Modifier.weight(1f), id = "settings-search")
                Spacer(Modifier.width(S.md))
                VButton("Classic options", ::classic, Kind.SECONDARY, Icons.appWindow, compact, id = "settings-classic")
            },
        ) { compact ->
            Row(Modifier.fillMaxSize()) {
                // sidebar: sections with line icons, active row = raised neutral pill (STYLE-NOTES §2)
                Panel(Modifier.width(if (compact) 190.dp else 236.dp).fillMaxHeight(), padding = if (compact) S.sm else S.md, id = "settings-sidebar") {
                    // 13 sections don't fit a 480 px window: the cut-off last row needs the same scroll thumb as the lists
                    val sideScroll = rememberScrollState()
                    Column(Modifier.fillMaxSize().scrollThumb(sideScroll).verticalScroll(sideScroll)) {
                        for (sct in all) SideItem(sct, sct.id == current.id && query.isBlank(), compact) { section = sct.id; query = "" }
                    }
                }
                Spacer(Modifier.width(if (compact) S.md else S.lg))
                Panel(Modifier.weight(1f).fillMaxHeight(), padding = if (compact) S.md else S.lg, id = "settings-content") {
                    val (title, rows) = if (query.isBlank()) current.title to current.items.map { current to it }
                    else "Results for “$query”" to all.flatMap { s -> s.items.filter { it.title.contains(query, true) }.map { s to it } }
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        BasicText(title, Modifier.weight(1f), style = textStyle(if (compact) T.bodyLg else T.title, C.text, FontWeight.SemiBold, family = T.display), maxLines = 1, overflow = TextOverflow.Ellipsis)
                    }
                    Spacer(Modifier.height(S.sm))
                    if (rows.isEmpty()) EmptyState(PI.search, "Nothing found", "No setting is called anything like “$query”.")
                    val listState = androidx.compose.foundation.lazy.rememberLazyListState()
                    Box(Modifier.fillMaxSize()) {
                    // rows never wider than ~900 dp: on an ultrawide the label sat a hand's width from its control
                    LazyColumn(Modifier.fillMaxHeight().widthIn(max = 900.dp).fillMaxWidth().scrollThumb(listState), state = listState) {
                        itemsIndexed(rows, key = { i, (s, it) -> s.id + "/" + i + "/" + it.title }) { _, (s, it) ->
                            Column {
                                if (query.isNotBlank()) BasicText(s.title.uppercase(), style = textStyle(T.caption, C.textFaint, FontWeight.SemiBold, T.capsTracking))
                                ItemRow(it, compact)
                                Box(Modifier.fillMaxWidth().height(1.dp).background(C.rim.copy(alpha = 0.5f)))
                            }
                        }
                    }
                        ScrollFades(listState)
                    }
                }
            }
        }
    }

    @Composable
    private fun SideItem(s: Section, active: Boolean, compact: Boolean, onClick: () -> Unit) {
        val source = remember { MutableInteractionSource() }
        val hovered by source.collectIsHoveredAsState()
        val focused by source.collectIsFocusedAsState()
        val lit by animateFloatAsState(if (active) 1f else if (hovered || focused) 0.5f else 0f, M.hover())
        val shape = RoundedCornerShape(R.md)
        val density = LocalDensity.current.density
        Row(
            Modifier.fillMaxWidth().height(if (compact) 34.dp else 40.dp)
                .onGloballyPositioned { Harness.cardBounds("settings-${s.id}", it.boundsInRoot(), density) }
                .clip(shape)
                .background(Color.White.copy(alpha = 0.10f * lit), shape)
                .border(if (focused) 2.dp else 1.dp, if (focused) C.focus else Color.White.copy(alpha = 0.08f * lit), shape)
                .clickable(interactionSource = source, indication = null, onClick = onClick)
                .padding(horizontal = if (compact) 8.dp else 12.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Icon(s.icon, lerpColor(C.textMuted, C.text, lit), if (compact) 15.dp else 17.dp)
            Spacer(Modifier.width(if (compact) 8.dp else 12.dp))
            BasicText(s.title, style = textStyle(if (compact) T.bodySm else T.body, lerpColor(C.textSecondary, C.text, lit), FontWeight.Medium, family = T.display), maxLines = 1, overflow = TextOverflow.Ellipsis)
        }
    }

    @Composable
    private fun ItemRow(item: Item, compact: Boolean) {
        @Suppress("UNUSED_VARIABLE") val r = rev
        when (item) {
            is Item.Opt -> OptRow(item.o, compact)
            // the value is read inside the control's own scope (with rev), so a click redraws it at once
            is Item.Flag -> Line(item.title, item.body, id = "flag-${item.title}") { @Suppress("UNUSED_VARIABLE") val r2 = rev; Toggle(item.get(), { item.set(it); rev++ }, id = "toggle-${item.title}") }
            is Item.Num -> {
                var live by remember(item) { mutableStateOf<Float?>(null) }
                Line(item.title, item.body, id = "opt-${item.title}") {
                    @Suppress("UNUSED_VARIABLE") val r2 = rev
                    val v = live ?: item.get()
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        BasicText("${v.roundToInt()}${item.unit}", Modifier.width(if (compact) 60.dp else 72.dp),
                            style = textStyle(T.bodySm, C.text, FontWeight.Medium, tabular = true).copy(textAlign = TextAlign.End), maxLines = 1)
                        Spacer(Modifier.width(S.md))
                        SliderBar(v / item.max, { f -> live = (f * item.max).roundToInt().toFloat() }, {
                            live?.let(item.set); live = null; rev++
                        }, step = 0.05f, modifier = Modifier.width(if (compact) 170.dp else 240.dp), id = "slider-${item.title}")
                    }
                }
            }
            is Item.Pick -> Line(item.title, item.body) {
                @Suppress("UNUSED_VARIABLE") val r2 = rev
                Choice(item.labels, item.get(), { item.set(it); rev++ }, compact, Modifier.width(if (compact) 260.dp else 360.dp), id = "choice-${item.title}")
            }
            is Item.Link -> Line(item.title, item.body) { VButton("Open", item.action, Kind.SECONDARY, Icons.arrowRight, compact = true, id = "link-${item.title}") }
            is Item.Note -> Line(item.title, null) {
                BasicText(item.body, Modifier.widthIn(max = 360.dp), style = textStyle(T.bodySm, C.textSecondary).copy(textAlign = TextAlign.End), maxLines = 3, overflow = TextOverflow.Ellipsis)
            }
        }
    }

    @Suppress("UNCHECKED_CAST")
    @Composable
    private fun OptRow(o0: OptionInstance<*>, compact: Boolean) {
        @Suppress("UNUSED_VARIABLE") val r = rev
        val o = o0 as OptionInstance<Any>
        val caption = o.caption.string
        val values = o.values()
        val density = LocalDensity.current.density
        when (values) {
            is OptionInstance.SliderableValueSet<*> -> {
                val sv = values as OptionInstance.SliderableValueSet<Any>
                var pending by remember(o) { mutableStateOf<Any?>(null) }
                val shownValue = pending ?: o.get()
                Line(caption, null, id = "opt-$caption") {
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        BasicText(valueLabel(o, shownValue), Modifier.width(if (compact) 84.dp else 110.dp),
                            style = textStyle(T.bodySm, C.text, FontWeight.Medium, tabular = true).copy(textAlign = TextAlign.End), maxLines = 1, overflow = TextOverflow.Ellipsis)
                        Spacer(Modifier.width(S.md))
                        SliderBar(sv.toSliderValue(shownValue!!).toFloat(), { f ->
                            val nv = sv.fromSliderValue(f.toDouble())
                            // shown at once (pending is state); written at once only where the game applies it live
                            pending = nv
                            if (sv.applyValueImmediately()) o.set(nv)
                        }, {
                            pending?.let { o.set(it); pending = null }
                            if (o === gameOptions.guiScale()) client.resizeDisplay()
                            rev++
                        }, modifier = Modifier.width(if (compact) 170.dp else 240.dp), id = "slider-$caption",
                            snapTo = { f -> runCatching { sv.toSliderValue(sv.fromSliderValue(f.toDouble())).toFloat() }.getOrDefault(f) })
                    }
                }
            }
            is OptionInstance.CycleableValueSet<*> -> {
                val cv = values as OptionInstance.CycleableValueSet<Any>
                val list = runCatching { cv.valueListSupplier().selectedList }.getOrDefault(emptyList())
                val cur = o.get()
                if (cur is Boolean && list.size == 2) {
                    Line(caption, null) { @Suppress("UNUSED_VARIABLE") val r2 = rev; Toggle(o.get() as Boolean, { v -> cv.valueSetter().set(o, v); rev++ }, id = "toggle-$caption") }
                } else {
                    Line(caption, null) {
                        @Suppress("UNUSED_VARIABLE") val r2 = rev
                        Choice(list.map { valueLabel(o, it) }, list.indexOf(o.get()), { i -> cv.valueSetter().set(o, list[i]); rev++ }, compact,
                            Modifier.width(if (compact) 260.dp else 360.dp), maxSegments = if (compact) 3 else 4, id = "choice-$caption")
                    }
                }
            }
            else -> Line(caption, null) { BasicText(valueLabel(o, o.get()), style = textStyle(T.bodySm, C.textSecondary)) }
        }
    }

    @Composable
    private fun Line(title: String, body: String?, id: String? = null, control: @Composable () -> Unit) {
        ForgetOnDispose(id)
        val density = LocalDensity.current.density
        Row(
            Modifier.fillMaxWidth().padding(vertical = 9.dp)
                .then(if (id != null) Modifier.onGloballyPositioned { Harness.cardBounds(id, it.boundsInRoot(), density) } else Modifier),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Column(Modifier.weight(1f).padding(end = S.lg)) {
                BasicText(title, style = textStyle(T.body, C.text, FontWeight.Medium), maxLines = 1, overflow = TextOverflow.Ellipsis)
                if (!body.isNullOrBlank()) BasicText(body, style = textStyle(T.bodySm, C.textMuted), maxLines = 2, overflow = TextOverflow.Ellipsis)
            }
            control()
        }
    }

    /** The option's own value text, without the "Caption: " prefix most of them carry. */
    @Suppress("UNCHECKED_CAST")
    private fun valueLabel(o: OptionInstance<Any>, v: Any?): String {
        val full = runCatching { (o.toString as Function<Any?, Component>).apply(v).string }.getOrDefault(v.toString())
        val cap = o.caption.string
        // "Caption: value" in most languages, "Caption：value" (full-width colon) in Japanese/Chinese: 0.5.2 only
        // stripped the ASCII form, so Japanese rows showed "描画距離：12チ…" with the number cut off
        if (cap.isNotEmpty() && full.startsWith(cap)) {
            val rest = full.substring(cap.length).trimStart()
            if (rest.startsWith(":") || rest.startsWith("：")) return rest.substring(1).trim()
        }
        return full.trim()
    }

    companion object {
        /** Remembered across visits and round trips through vanilla sub-screens. */
        private var lastSection = "video"
    }
}
