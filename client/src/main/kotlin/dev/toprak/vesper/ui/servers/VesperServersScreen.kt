package dev.toprak.vesper.ui.servers

import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsFocusedAsState
import androidx.compose.foundation.interaction.collectIsHoveredAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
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
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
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
import dev.toprak.vesper.ScreenSwaps
import dev.toprak.vesper.Vesper
import dev.toprak.vesper.dev.Harness
import dev.toprak.vesper.net.NetworkCards
import dev.toprak.vesper.net.QuickJoin
import dev.toprak.vesper.ui.Icon
import dev.toprak.vesper.ui.Icons
import dev.toprak.vesper.ui.kit.Chip
import dev.toprak.vesper.ui.kit.Choice
import dev.toprak.vesper.ui.kit.Dialog
import dev.toprak.vesper.ui.kit.ConfirmDialog
import dev.toprak.vesper.ui.kit.EmptyState
import dev.toprak.vesper.ui.kit.FormField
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
import dev.toprak.vesper.ui.kit.plain
import dev.toprak.vesper.ui.lerpColor
import dev.toprak.vesper.ui.textStyle
import net.minecraft.SharedConstants
import net.minecraft.client.gui.screens.ConnectScreen
import net.minecraft.client.gui.screens.Screen
import net.minecraft.client.gui.screens.multiplayer.JoinMultiplayerScreen
import net.minecraft.client.multiplayer.ServerData
import net.minecraft.client.multiplayer.ServerList
import net.minecraft.client.multiplayer.ServerStatusPinger
import net.minecraft.client.multiplayer.resolver.ServerAddress
import net.minecraft.client.resources.language.I18n
import net.minecraft.client.server.LanServer
import net.minecraft.client.server.LanServerDetection
import net.minecraft.network.chat.Component
import net.minecraft.server.network.EventLoopGroupHolder
import java.net.UnknownHostException
import java.util.concurrent.Executors
import dev.toprak.vesper.ui.VesperTokens.Color_ as C
import dev.toprak.vesper.ui.VesperTokens.Motion as M
import dev.toprak.vesper.ui.VesperTokens.Radius as R
import dev.toprak.vesper.ui.VesperTokens.Space as S
import dev.toprak.vesper.ui.VesperTokens.Type as T

/** Where an entry comes from: the saved list (servers.dat), the LAN, or the built-in Toprak Network quick join. */
internal enum class Origin { SAVED, LAN, NETWORK }

internal class Entry(val data: ServerData, val origin: Origin) {
    var startedAt = 0L
    var iconOf: ByteArray? = null
    var icon: ImageBitmap? = null
    val key: String get() = "${origin.name}:${data.ip}:${System.identityHashCode(data)}"
}

internal sealed interface Edit {
    data class Add(val name: String = I18n.get("selectServer.defaultName"), val ip: String = "") : Edit
    data class Change(val index: Int) : Edit
    data object Direct : Edit
}

/**
 * The Vesper server list (replaces vanilla Multiplayer). Reads and writes the game's own servers.dat through
 * [ServerList] (order, names, icons, resource-pack choice), pings every entry with the game's
 * [ServerStatusPinger] (MOTD, players, version, favicon, latency), scans the LAN with the game's detector, and joins
 * through the vanilla ConnectScreen. The Toprak Network quick join sits on top unless it is already saved.
 */
class VesperServersScreen(parent: Screen?) : VesperPage(parent, ScreenSwaps.Kind.SERVERS) {
    private val servers = ServerList(client).apply { runCatching { load() }.onFailure { Vesper.log.warn("Couldn't read servers.dat", it) } }
    private val pinger = ServerStatusPinger()
    private var rev by mutableIntStateOf(0)
    private var saved by mutableStateOf(readSaved())
    private val network = Entry(ServerData("Toprak Network", NetworkCards.NETWORK, ServerData.Type.OTHER), Origin.NETWORK)
    private var lan by mutableStateOf<List<Entry>>(emptyList())
    private var selected by mutableStateOf<Entry?>(saved.firstOrNull())
    private var dialog by mutableStateOf<Edit?>(null)
    private var confirmDelete by mutableStateOf<Entry?>(null)

    private val lanList = LanServerDetection.LanServerList()
    private var lanDetector: LanServerDetection.LanServerDetector? = null

    init {
        dismissOverlay = {
            when {
                confirmDelete != null -> { confirmDelete = null; true }
                dialog != null -> { dialog = null; true }
                else -> false
            }
        }
    }

    private fun readSaved() = (0 until servers.size()).map { Entry(servers.get(it), Origin.SAVED) }

    private val showNetwork get() = saved.none { it.data.ip.trim().equals(NetworkCards.NETWORK, true) }

    private var openedAt = System.currentTimeMillis()
    /** The LAN result line flips once from "Scanning…" (a 60 ms tick window missed it on a slow tick). */
    private var scanSettled = false
    /** removed() cancels the pings in flight; coming back (a failed join, Cancel on the connect screen) asks again. */
    private var pingsCancelled = false

    override fun init() {
        super.init()
        if (pingsCancelled) {
            pingsCancelled = false
            openedAt = System.currentTimeMillis(); scanSettled = false
            // 0.5.3 left them on PINGING with their old start time, so the 10 s timeout below turned every server
            // that hadn't answered yet into a red "No answer" right away
            for (e in all()) if (e.origin != Origin.LAN && e.data.state() == ServerData.State.PINGING) e.data.setState(ServerData.State.INITIAL)
        }
        if (lanDetector == null) lanDetector = runCatching { LanServerDetection.LanServerDetector(lanList).apply { isDaemon = true; start() } }
            .onFailure { Vesper.log.warn("LAN scan unavailable", it) }.getOrNull()
        pingAll(force = false)
        Harness.serversOpened(this)
    }

    override fun removed() {
        super.removed()
        lanDetector?.interrupt(); lanDetector = null
        runCatching { pinger.removeAll() }
        pingsCancelled = true
    }

    override fun tick() {
        super.tick()
        runCatching { pinger.tick() }
        // LAN worlds announce themselves every 1.5 s; the list keeps what it heard
        if (!scanSettled && System.currentTimeMillis() - openedAt >= 6000) { scanSettled = true; rev++ } // flip "Scanning…" to its result once
        lanList.takeDirtyServers()?.let { found: List<LanServer> ->
            lan = found.map { s -> lan.firstOrNull { it.data.ip == s.address } ?: Entry(ServerData(s.motd, s.address, ServerData.Type.LAN), Origin.LAN) }
            rev++
        }
        // the game's pinger reports a failed connection (unknown host, refused) only through the MOTD it writes: show it
        // as unreachable at once instead of "Checking status…" next to "Can't connect" for 10 s; a ping that never
        // answers at all would sit on "pinging" forever
        val now = System.currentTimeMillis()
        for (e in all()) if (e.data.state() == ServerData.State.PINGING && e.startedAt != 0L) {
            val failed = (e.data.motd?.contents as? net.minecraft.network.chat.contents.TranslatableContents)?.key?.startsWith("multiplayer.status.cannot") == true
            if (failed) { e.data.setState(ServerData.State.UNREACHABLE); rev++ }
            else if (now - e.startedAt > 10_000) { e.data.setState(ServerData.State.UNREACHABLE); e.data.motd = Component.literal("No answer"); rev++ }
        }
    }

    private fun all(): List<Entry> = (if (showNetwork) listOf(network) else emptyList()) + saved + lan

    fun pingAll(force: Boolean) {
        for (e in all()) if (e.origin != Origin.LAN && (force || e.data.state() == ServerData.State.INITIAL)) ping(e)
    }

    private fun ping(e: Entry) {
        val d = e.data
        d.setState(ServerData.State.PINGING)
        d.motd = Component.empty(); d.status = Component.empty()
        e.startedAt = System.currentTimeMillis()
        rev++
        val group = EventLoopGroupHolder.remote(client.options.useNativeTransport())
        io.execute {
            try {
                pinger.pingServer(d,
                    // icon / MOTD changed: the game saves servers.dat in this case too
                    { client.execute { if (e.origin == Origin.SAVED) runCatching { servers.save() }; rev++ } },
                    {
                        d.setState(if (d.protocol == SharedConstants.getCurrentVersion().protocolVersion()) ServerData.State.SUCCESSFUL else ServerData.State.INCOMPATIBLE)
                        client.execute { rev++ }
                    },
                    group)
            } catch (x: UnknownHostException) {
                d.setState(ServerData.State.UNREACHABLE); d.motd = Component.translatable("multiplayer.status.cannot_resolve")
                client.execute { rev++ }
            } catch (x: Exception) {
                d.setState(ServerData.State.UNREACHABLE); d.motd = Component.translatable("multiplayer.status.cannot_connect")
                client.execute { rev++ }
            }
        }
    }

    internal fun join(e: Entry) {
        if (e.origin == Origin.NETWORK) { later { QuickJoin.join(this, NetworkCards.all.first()) }; return }
        later { ConnectScreen.startConnecting(this, client, ServerAddress.parseString(e.data.ip), e.data, false, null) }
    }

    private fun persist() {
        runCatching { servers.save() }.onFailure { Vesper.log.warn("Couldn't write servers.dat", it) }
        val sel = selected?.data
        saved = readSaved()
        selected = saved.firstOrNull { it.data === sel } ?: selected?.takeIf { it.origin != Origin.SAVED }
        rev++
    }

    fun addServer(name: String, ip: String, pack: ServerData.ServerPackStatus) {
        val d = ServerData(name.ifBlank { I18n.get("selectServer.defaultName") }, ip.trim(), ServerData.Type.OTHER)
        d.setResourcePackStatus(pack)
        // a hidden entry with the same address (from a past "Direct connect") is made visible instead of duplicated
        val unhidden = runCatching { servers.unhide(d.ip) }.getOrNull()
        if (unhidden != null) { unhidden.copyNameIconFrom(d); unhidden.setResourcePackStatus(pack) } else servers.add(d, false)
        persist()
        selected = saved.firstOrNull { it.data.ip == d.ip }
        selected?.let { ping(it) }
    }

    fun changeServer(index: Int, name: String, ip: String, pack: ServerData.ServerPackStatus) {
        val d = servers.get(index)
        val ipChanged = d.ip != ip.trim()
        d.name = name.ifBlank { d.name }; d.ip = ip.trim(); d.setResourcePackStatus(pack)
        persist()
        if (ipChanged) saved.getOrNull(index)?.let { it.data.setIconBytes(null); ping(it) }
    }

    internal fun delete(e: Entry) {
        confirmDelete = null
        servers.remove(e.data)
        persist()
        if (selected === e) selected = saved.firstOrNull()
    }

    internal fun move(e: Entry, by: Int) {
        val i = saved.indexOf(e); val j = i + by
        if (i < 0 || j !in saved.indices) return
        servers.swap(i, j)
        persist()
        selected = saved[j]
    }

    fun directJoin(ip: String) {
        dialog = null
        client.options.lastMpIp = ip.trim(); client.options.save()
        val d = ServerData(I18n.get("selectServer.defaultName"), ip.trim(), ServerData.Type.OTHER)
        later { ConnectScreen.startConnecting(this, client, ServerAddress.parseString(d.ip), d, false, null) }
    }

    fun classic() = go { ScreenSwaps.classic(JoinMultiplayerScreen(ScreenSwaps.parentOr(parent))) }

    @Composable
    override fun compose() {
        @Suppress("UNUSED_VARIABLE") val r = rev
        var query by remember { mutableStateOf("") }
        PageScaffold(
            title = "Servers", active = PageId.SERVERS, nav = pageNav, onBack = ::back,
            toolbar = { compact ->
                SearchField(query, { query = it }, "Search servers", compact, Modifier.weight(1f), id = "servers-search")
                Spacer(Modifier.width(S.md))
                VButton("Add server", { dialog = Edit.Add() }, Kind.PRIMARY, Icons.plus, compact, id = "servers-add")
                Spacer(Modifier.width(S.sm))
                VButton("Direct connect", { dialog = Edit.Direct }, Kind.SECONDARY, PI.link, compact, id = "servers-direct")
                Spacer(Modifier.width(S.xs))
                RoundIcon(Icons.refresh, "Refresh", compact, { pingAll(force = true) }, id = "servers-refresh")
                RoundIcon(Icons.appWindow, "Classic server list", compact, ::classic, id = "servers-classic")
            },
            overlay = { Overlays() },
        ) { compact ->
            fun match(e: Entry) = query.isBlank() || plain(e.data.name).contains(query, true) || e.data.ip.contains(query, true)
            Row(Modifier.fillMaxSize()) {
                Panel(Modifier.weight(1f).fillMaxHeight(), padding = if (compact) S.sm else S.md) {
                    val listState = androidx.compose.foundation.lazy.rememberLazyListState()
                    Box(Modifier.fillMaxSize()) {
                    LazyColumn(Modifier.fillMaxSize().scrollThumb(listState), state = listState, verticalArrangement = Arrangement.spacedBy(if (compact) 6.dp else 8.dp)) {
                        if (showNetwork && match(network)) {
                            item("h-net") { SectionHeader("Quick join", Modifier.padding(horizontal = S.sm)) }
                            item("net") { ServerCard(network, selected === network, compact) }
                        }
                        val shown = saved.filter(::match)
                        item("h-saved") {
                            SectionHeader(if (saved.isEmpty()) "Saved servers" else "Saved servers · ${saved.size}", Modifier.padding(start = S.sm, end = S.sm, top = S.sm))
                        }
                        if (saved.isEmpty()) item("empty") {
                            EmptyState(Icons.server, "No saved servers", "Add one with its address, or connect directly without saving.") {
                                VButton("Add server", { dialog = Edit.Add() }, Kind.SECONDARY, Icons.plus)
                            }
                        }
                        items(shown, key = { it.key }) { e -> ServerCard(e, selected === e, compact) }
                        item("h-lan") {
                            SectionHeader("Local network", Modifier.padding(start = S.sm, end = S.sm, top = S.sm)) {
                                if (lan.isEmpty()) BasicText(if (System.currentTimeMillis() - openedAt < 6000) "Scanning…" else "Nothing found",
                                    style = textStyle(T.caption, C.textMuted))
                            }
                        }
                        if (lan.isEmpty() && System.currentTimeMillis() - openedAt >= 6000) item("lan-hint") {
                            BasicText("Worlds opened to LAN on this network show up here by themselves.", Modifier.padding(horizontal = S.sm),
                                style = textStyle(T.bodySm, C.textMuted))
                        }
                        items(lan.filter(::match), key = { it.key }) { e -> ServerCard(e, selected === e, compact) }
                    }
                        ScrollFades(listState)
                    }
                }
                Spacer(Modifier.width(if (compact) S.md else S.lg))
                Detail(selected, compact, Modifier.width(if (compact) 260.dp else 340.dp).fillMaxHeight())
            }
        }
    }

    @Composable
    private fun BoxScope.Overlays() {
        confirmDelete?.let { e ->
            ConfirmDialog("Remove “${plain(e.data.name).ifBlank { e.data.ip }}”?", "It disappears from your saved servers (servers.dat). You can add it again any time.",
                "Remove", danger = true, onConfirm = { delete(e) }, onDismiss = { confirmDelete = null })
        }
        when (val d = dialog) {
            null -> {}
            is Edit.Direct -> AddressDialog(
                title = "Direct connect", confirm = "Join", initialName = null, initialIp = client.options.lastMpIp ?: "",
                initialPack = ServerData.ServerPackStatus.PROMPT,
            ) { _, ip, _ -> directJoin(ip) }
            is Edit.Add -> AddressDialog("Add server", "Save", d.name, d.ip, ServerData.ServerPackStatus.PROMPT) { n, ip, p -> dialog = null; addServer(n, ip, p) }
            is Edit.Change -> {
                val s = servers.get(d.index)
                AddressDialog("Edit server", "Save", s.name, s.ip, s.resourcePackStatus) { n, ip, p -> dialog = null; changeServer(d.index, n, ip, p) }
            }
        }
    }

    @Composable
    private fun BoxScope.AddressDialog(
        title: String, confirm: String, initialName: String?, initialIp: String, initialPack: ServerData.ServerPackStatus,
        onDone: (String, String, ServerData.ServerPackStatus) -> Unit,
    ) {
        var name by remember { mutableStateOf(initialName ?: "") }
        var ip by remember { mutableStateOf(initialIp) }
        var pack by remember { mutableStateOf(initialPack) }
        val valid = ip.isNotBlank() && ServerAddress.isValidAddress(ip.trim())
        val focus = remember { FocusRequester() }
        LaunchedEffect(Unit) { runCatching { focus.requestFocus() } }
        val submit = { if (valid) onDone(name, ip, pack) }
        Dialog({ dialog = null }) {
            BasicText(title, style = textStyle(T.title, C.text, FontWeight.SemiBold, family = T.display))
            Spacer(Modifier.height(S.lg))
            if (initialName != null) {
                FormField("Name", name, { name = it }, placeholder = "Minecraft Server", focus = focus, onSubmit = submit, id = "dialog-name")
                Spacer(Modifier.height(S.md))
            }
            FormField("Address", ip, { ip = it }, placeholder = "play.example.com", onSubmit = submit,
                focus = if (initialName == null) focus else null,
                error = if (ip.isNotBlank() && !valid) "That doesn't look like a server address." else null,
                hint = "Host name or IP, with :port if it isn't 25565.", id = "dialog-address")
            if (initialName != null) {
                Spacer(Modifier.height(S.md))
                BasicText("Server resource packs", style = textStyle(T.caption, C.textSecondary, FontWeight.Medium))
                Spacer(Modifier.height(6.dp))
                val packs = listOf(ServerData.ServerPackStatus.PROMPT, ServerData.ServerPackStatus.ENABLED, ServerData.ServerPackStatus.DISABLED)
                Choice(listOf("Ask", "Always", "Never"), packs.indexOf(pack), { pack = packs[it] }, false, Modifier.fillMaxWidth())
            }
            Spacer(Modifier.height(S.xl))
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.End) {
                VButton("Cancel", { dialog = null }, Kind.GHOST)
                Spacer(Modifier.width(S.sm))
                VButton(confirm, { submit() }, Kind.PRIMARY, enabled = valid, id = "dialog-confirm")
            }
        }
    }

    @Composable
    private fun ServerCard(e: Entry, isSelected: Boolean, compact: Boolean) {
        val source = remember { MutableInteractionSource() }
        val hovered by source.collectIsHoveredAsState()
        val focused by source.collectIsFocusedAsState()
        val lit by animateFloatAsState(if (hovered || focused) 1f else 0f, M.hover())
        var lastClick by remember { mutableLongStateOf(0L) }
        val shape = RoundedCornerShape(R.lg)
        val density = LocalDensity.current.density
        @Suppress("UNUSED_VARIABLE") val r = rev
        val d = e.data
        Row(
            Modifier.fillMaxWidth()
                .onGloballyPositioned { Harness.cardBounds("server-${d.ip}", it.boundsInRoot(), density) }
                .clip(shape)
                .background(lerpColor(Color.White.copy(alpha = if (isSelected) 0.08f else 0.03f), Color.White.copy(alpha = 0.10f), lit), shape)
                .border(if (isSelected || focused) 2.dp else 1.dp, if (focused) C.focus else if (isSelected) C.accentHover else C.rim, shape)
                .clickable(interactionSource = source, indication = null) {
                    val now = System.currentTimeMillis()
                    if (isSelected && now - lastClick < 400) join(e) else selected = e
                    lastClick = now
                }
                .padding(if (compact) 8.dp else 10.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Favicon(e, if (compact) 44.dp else 52.dp)
            Spacer(Modifier.width(if (compact) S.md else 14.dp))
            Column(Modifier.weight(1f)) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    BasicText(plain(d.name).ifBlank { d.ip }, Modifier.weight(1f, fill = false), style = textStyle(if (compact) T.body else 15.sp, C.text, FontWeight.SemiBold, family = T.display), maxLines = 1, overflow = TextOverflow.Ellipsis)
                    if (e.origin == Origin.LAN) { Spacer(Modifier.width(6.dp)); Chip("LAN") }
                    if (e.origin == Origin.NETWORK) { Spacer(Modifier.width(6.dp)); Chip("Quick join", C.accentHover) }
                }
                Spacer(Modifier.height(2.dp))
                BasicText(motdLine(e), style = textStyle(T.bodySm, if (d.state() == ServerData.State.UNREACHABLE || d.state() == ServerData.State.INCOMPATIBLE) C.danger else C.textSecondary, tabular = true), maxLines = if (compact) 1 else 2, overflow = TextOverflow.Ellipsis)
            }
            Spacer(Modifier.width(S.sm))
            Column(horizontalAlignment = Alignment.End) {
                val p = d.players
                val answered = d.state() == ServerData.State.SUCCESSFUL || d.state() == ServerData.State.INCOMPATIBLE
                if (e.origin != Origin.LAN) {
                    // same two lines on every card, so the bars line up down the list
                    BasicText(if (answered && p != null) "${p.online()}/${p.max()}" else "–", style = textStyle(T.bodySm, if (answered) C.text else C.textFaint, FontWeight.Medium, tabular = true))
                    Spacer(Modifier.height(4.dp))
                    PingBars(d)
                }
            }
        }
    }

    @Composable
    private fun Detail(e: Entry?, compact: Boolean, modifier: Modifier) {
        Panel(modifier, padding = if (compact) S.md else S.lg) {
            @Suppress("UNUSED_VARIABLE") val r = rev
            if (e == null) { EmptyState(Icons.server, "Pick a server", "Its status and actions show up here."); return@Panel }
            val d = e.data
            // status and MOTD scroll, the actions stay in reach (small windows)
            Column(Modifier.weight(1f).fillMaxWidth().verticalScroll(androidx.compose.foundation.rememberScrollState())) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Favicon(e, if (compact) 56.dp else 72.dp)
                Spacer(Modifier.width(S.md))
                Column(Modifier.weight(1f)) {
                    BasicText(plain(d.name).ifBlank { d.ip }, style = textStyle(if (compact) T.bodyLg else T.title, C.text, FontWeight.SemiBold, family = T.display), maxLines = 2, overflow = TextOverflow.Ellipsis)
                    if (!client.options.hideServerAddress) BasicText(d.ip, style = textStyle(T.caption, C.textMuted), maxLines = 2, overflow = TextOverflow.Ellipsis)
                }
            }
            Spacer(Modifier.height(S.lg))
            Row(verticalAlignment = Alignment.CenterVertically) {
                Box(Modifier.size(8.dp).background(statusColor(d), androidx.compose.foundation.shape.CircleShape))
                Spacer(Modifier.width(8.dp))
                BasicText(statusText(d), style = textStyle(T.bodySm, C.text, FontWeight.Medium, tabular = true))
            }
            Spacer(Modifier.height(S.sm))
            val motd = plain(d.motd?.string)
            if (motd.isNotBlank() && d.state() != ServerData.State.UNREACHABLE) {
                Box(Modifier.fillMaxWidth().background(C.bgDeep.copy(alpha = 0.4f), RoundedCornerShape(R.md)).border(1.dp, C.rim, RoundedCornerShape(R.md)).padding(S.md)) {
                    BasicText(motd, style = textStyle(T.bodySm, C.textSecondary, lineHeight = 1.4f), maxLines = 4, overflow = TextOverflow.Ellipsis)
                }
                Spacer(Modifier.height(S.sm))
            }
            plain(d.version?.string).takeIf { it.isNotBlank() && d.state() != ServerData.State.UNREACHABLE }?.let {
                Row { BasicText("Server", Modifier.width(80.dp), style = textStyle(T.bodySm, C.textMuted)); BasicText(it, style = textStyle(T.bodySm, if (d.state() == ServerData.State.INCOMPATIBLE) C.danger else C.text, FontWeight.Medium), maxLines = 1) }
            }
            }
            Spacer(Modifier.height(S.sm))
            VButton(if (e.origin == Origin.NETWORK) "Join Toprak Network" else "Join server", { join(e) }, Kind.PRIMARY, Icons.playSolid, compact, fill = true, id = "server-join")
            if (e.origin == Origin.SAVED) {
                Spacer(Modifier.height(S.sm))
                val idx = saved.indexOf(e)
                Row(horizontalArrangement = Arrangement.spacedBy(S.sm)) {
                    VButton("Edit", { dialog = Edit.Change(idx) }, Kind.SECONDARY, PI.pencil, compact = true, modifier = Modifier.weight(1f), id = "server-edit")
                    if (compact) {
                        // the narrow column has no room for three labels: order moves become icon buttons with hover labels
                        RoundIcon(PI.arrowUp, "Move up", true, { move(e, -1) }, enabled = idx > 0)
                        RoundIcon(PI.arrowDown, "Move down", true, { move(e, 1) }, enabled = idx in 0 until saved.size - 1)
                    } else {
                        VButton("Up", { move(e, -1) }, Kind.SECONDARY, PI.arrowUp, compact = true, modifier = Modifier.weight(1f), enabled = idx > 0)
                        VButton("Down", { move(e, 1) }, Kind.SECONDARY, PI.arrowDown, compact = true, modifier = Modifier.weight(1f), enabled = idx in 0 until saved.size - 1)
                    }
                }
                Spacer(Modifier.height(S.sm))
                VButton("Remove…", { confirmDelete = e }, Kind.DANGER, PI.trash, compact = true, fill = true, id = "server-delete")
            } else if (e.origin == Origin.LAN) {
                Spacer(Modifier.height(S.sm))
                VButton("Save to list", { addServer(d.name, d.ip, ServerData.ServerPackStatus.PROMPT) }, Kind.SECONDARY, Icons.plus, compact = true, fill = true)
            }
        }
    }

    @Composable
    private fun Favicon(e: Entry, size: Dp) {
        val bytes = e.data.iconBytes
        if (bytes !== e.iconOf) { e.iconOf = bytes; e.icon = bytes?.let { decodeImage(it) } }
        val shape = RoundedCornerShape(R.md + 2.dp)
        Box(
            Modifier.size(size).clip(shape)
                .background(Brush.linearGradient(listOf(Color(0xFF26315A), Color(0xFF141A2B))), shape)
                .border(1.dp, C.rim, shape),
            contentAlignment = Alignment.Center,
        ) {
            val img = e.icon
            if (img != null) Image(img, null, Modifier.fillMaxSize(), contentScale = ContentScale.Crop, filterQuality = FilterQuality.None)
            else Icon(if (e.origin == Origin.LAN) Icons.wifi else if (e.origin == Origin.NETWORK) Icons.globe else Icons.server, C.text.copy(alpha = 0.8f), size * 0.42f, stroke = 1.8f)
        }
    }
}

private fun statusColor(d: ServerData): Color = when (d.state()) {
    ServerData.State.SUCCESSFUL -> C.ok
    ServerData.State.INCOMPATIBLE -> C.danger
    ServerData.State.UNREACHABLE -> C.danger
    else -> C.textFaint
}

private fun statusText(d: ServerData): String = when (d.state()) {
    ServerData.State.SUCCESSFUL, ServerData.State.INCOMPATIBLE -> buildString {
        val p = d.players
        append(if (p != null) "${p.online()} of ${p.max()} online" else "Online")
        if (d.ping >= 0) append(" · ${d.ping} ms")
        if (d.state() == ServerData.State.INCOMPATIBLE) append(" · different version")
    }
    ServerData.State.UNREACHABLE -> plain(d.motd?.string).ifBlank { null } ?: "Can't reach"
    ServerData.State.PINGING -> "Checking status…"
    else -> if (d.isLan) "On your network" else "Not checked yet"
}

private fun motdLine(e: Entry): String {
    val d = e.data
    return when {
        e.origin == Origin.LAN -> d.ip
        d.state() == ServerData.State.PINGING || d.state() == ServerData.State.INITIAL -> "Checking status…"
        else -> plain(d.motd?.string).replace('\n', ' ').trim().ifBlank { null } ?: statusText(d)
    }
}

/** Four rising bars like the vanilla list, coloured by latency; grey and animated-free while checking. */
@Composable
private fun PingBars(d: ServerData) {
    val ms = d.ping
    val ok = d.state() == ServerData.State.SUCCESSFUL || d.state() == ServerData.State.INCOMPATIBLE
    val bars = when { !ok -> 0; ms < 0 -> 4; ms < 150 -> 4; ms < 300 -> 3; ms < 600 -> 2; else -> 1 }
    val col = when { !ok && d.state() == ServerData.State.UNREACHABLE -> C.danger; !ok -> C.textFaint; bars >= 3 -> C.ok; bars == 2 -> C.warn; else -> C.danger }
    Canvas(Modifier.size(18.dp, 12.dp)) {
        val w = size.width / 7f
        for (i in 0 until 4) {
            val h = size.height * (0.35f + 0.65f * i / 3f)
            drawRoundRect(if (i < bars) col else Color.White.copy(alpha = 0.16f), Offset(i * 2 * w, size.height - h), Size(w, h), CornerRadius(w / 2, w / 2))
        }
    }
}

private val io = Executors.newCachedThreadPool { r -> Thread(r, "Vesper server ping").apply { isDaemon = true } }
