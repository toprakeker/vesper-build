package dev.toprak.vesper.account

import androidx.compose.animation.core.Animatable
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicText
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.layout.boundsInRoot
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import dev.toprak.vesper.ui.Icon
import dev.toprak.vesper.ui.Icons
import dev.toprak.vesper.ui.StarMark
import dev.toprak.vesper.ui.VesperOptions
import dev.toprak.vesper.ui.textStyle
import dev.toprak.vesper.vconfig.IconTap
import dev.toprak.vesper.vconfig.VcButton
import dev.toprak.vesper.vconfig.VcHarness
import dev.toprak.vesper.vconfig.VcIcons
import kotlinx.coroutines.delay
import net.minecraft.client.Minecraft
import net.minecraft.client.gui.screens.Screen
import net.minecraft.client.multiplayer.ClientLevel
import org.polyfrost.compose.minecraft.mc.McPlayerFace
import org.polyfrost.compose.minecraft.screen.ComposeScreen
import dev.toprak.vesper.ui.VesperTokens.Color_ as C
import dev.toprak.vesper.ui.VesperTokens.Motion as M
import dev.toprak.vesper.ui.VesperTokens.Radius as R
import dev.toprak.vesper.ui.VesperTokens.Space as S
import dev.toprak.vesper.ui.VesperTokens.Type as T

/** The account list with switch buttons (VesperConfig's Accounts page and the standalone [AccountsScreen]). */
@Composable
fun AccountsPage(onChanged: () -> Unit, say: (String) -> Unit) {
    val mc = Minecraft.getInstance()
    var rev by remember { mutableIntStateOf(Accounts.revision) }
    LaunchedEffect(Unit) { Accounts.refresh { rev = Accounts.revision } }
    // the list loads on a worker; follow it
    LaunchedEffect(Unit) { while (true) { delay(250); if (rev != Accounts.revision) rev = Accounts.revision } }
    @Suppress("UNUSED_VARIABLE") val r = rev
    var busy by remember { mutableStateOf<String?>(null) }
    val st = Accounts.state
    Row(verticalAlignment = Alignment.CenterVertically) {
        BasicText("The account the Vesper launcher started the game with, plus any signed in to the Modrinth App on this computer (read-only). Add accounts in the Vesper launcher.",
            Modifier.weight(1f), style = textStyle(T.caption, C.textMuted, lineHeight = 1.4f))
        Spacer(Modifier.width(S.md))
        VcButton("Refresh", Icons.refresh) { Accounts.refresh { rev = Accounts.revision } }
    }
    when (st) {
        is Accounts.Loading -> BasicText("Reading accounts…", style = textStyle(T.body, C.textMuted))
        is Accounts.Loaded -> {
            st.error?.let { Notice(it, warn = true) }
            if (!st.dbFound && st.accounts.size <= 1) Notice("To play on another account, add it in the Vesper launcher and start the game from there.", warn = false)
            val shape = RoundedCornerShape(R.lg)
            Column(Modifier.fillMaxWidth().clip(shape).background(C.surface.copy(alpha = 0.72f), shape).border(1.dp, C.stroke, shape)) {
                st.accounts.forEachIndexed { i, a ->
                    if (i > 0) Box(Modifier.fillMaxWidth().padding(horizontal = 16.dp).heightIn(min = 1.dp, max = 1.dp).background(C.stroke.copy(alpha = 0.7f)))
                    AccountRow(a, inUse = mc.user.profileId == a.uuid, busy = busy == a.uuid.toString()) {
                        busy = a.uuid.toString()
                        mc.schedule {
                            if (mc.level != null) mc.disconnectFromWorld(ClientLevel.DEFAULT_QUIT_MESSAGE)
                            val res = SessionSwitcher.switchTo(mc, a)
                            busy = null
                            say(res.message); onChanged(); rev++
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun Notice(text: String, warn: Boolean) {
    val c = if (warn) C.warn else C.focus
    val shape = RoundedCornerShape(R.md)
    Row(Modifier.fillMaxWidth().clip(shape).background(c.copy(alpha = 0.10f), shape).border(1.dp, c.copy(alpha = 0.35f), shape).padding(12.dp),
        verticalAlignment = Alignment.CenterVertically) {
        Icon(if (warn) VcIcons.alert else Icons.info, c, 16.dp); Spacer(Modifier.width(S.md))
        BasicText(text, style = textStyle(T.bodySm, C.text, lineHeight = 1.4f))
    }
}

@Composable
private fun AccountRow(a: Account, inUse: Boolean, busy: Boolean, onSwitch: () -> Unit) {
    val mc = Minecraft.getInstance()
    Row(
        Modifier.fillMaxWidth().heightIn(min = 64.dp).padding(horizontal = 16.dp, vertical = 10.dp)
            .onGloballyPositioned { VcHarness.bounds("account:${a.name}", it.boundsInRoot()) },
        verticalAlignment = Alignment.CenterVertically,
    ) {
        McPlayerFace(a.uuid, Modifier.clip(RoundedCornerShape(R.sm)), size = 40.dp)
        Spacer(Modifier.width(S.md))
        Column(Modifier.weight(1f)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                BasicText(a.name, style = textStyle(T.body, C.text, FontWeight.SemiBold), maxLines = 1, overflow = TextOverflow.Ellipsis)
                if (a.active) { Spacer(Modifier.width(8.dp)); Badge("Modrinth default", C.textMuted) }
                if (inUse) { Spacer(Modifier.width(8.dp)); Badge("Playing", C.ok) }
            }
            val left = a.minutesLeft()
            val line = when {
                a.source == Account.Source.LAUNCH && a.expiresAt == 0L -> "Signed in by the Vesper launcher"
                a.expired -> "Login expired. Open the Vesper launcher to refresh it."
                left < 120 -> "${a.source.label} · login refreshes in ${left} min (reopen the Vesper launcher to renew)"
                left < 48 * 60 -> "${a.source.label} · login valid for ${left / 60} h"
                left < Long.MAX_VALUE -> "${a.source.label} · login valid"
                else -> a.source.label
            }
            BasicText(line, style = textStyle(T.caption, if (a.expired) C.warn else C.textMuted), maxLines = 2)
        }
        Spacer(Modifier.width(S.md))
        when {
            inUse -> {}
            a.expired -> Row(verticalAlignment = Alignment.CenterVertically) {
                Icon(VcIcons.lock, C.textMuted, 14.dp); Spacer(Modifier.width(6.dp))
                BasicText("Needs refresh", style = textStyle(T.caption, C.textMuted, FontWeight.Medium))
            }
            else -> VcButton(if (busy) "Switching…" else if (mc.level != null) "Switch (leaves world)" else "Switch", VcIcons.swap, enabled = !busy, onClick = onSwitch)
        }
    }
}

@Composable
private fun Badge(text: String, color: androidx.compose.ui.graphics.Color) {
    val shape = RoundedCornerShape(50)
    Box(Modifier.clip(shape).background(color.copy(alpha = 0.14f), shape).padding(horizontal = 8.dp, vertical = 2.dp)) {
        BasicText(text, style = textStyle(11.sp, color, FontWeight.SemiBold))
    }
}

/** Standalone account switcher (from the title screen account pill and the pause menu). Esc goes back. */
class AccountsScreen(private val parent: Screen?) : ComposeScreen(RenderMode.ON_DEMAND, VesperOptions) {
    private var appear by mutableStateOf(0f)
    private var toast by mutableStateOf<String?>(null)

    @Composable
    override fun compose() {
        val a = remember { Animatable(0f) }
        LaunchedEffect(Unit) { a.animateTo(1f, M.page()) }
        appear = a.value
        BoxWithConstraints(Modifier.fillMaxSize().background(C.bgDeep.copy(alpha = 0.5f * a.value)), contentAlignment = Alignment.Center) {
            val shape = RoundedCornerShape(20.dp)
            Column(
                Modifier.width(minOf(620.dp, maxWidth - 40.dp).coerceAtLeast(0.dp)).heightIn(max = (maxHeight - 60.dp).coerceAtLeast(0.dp))
                    .graphicsLayer { alpha = a.value; val s = 0.965f + 0.035f * a.value; scaleX = s; scaleY = s }
                    .clip(shape).background(C.glassStrong, shape).border(1.dp, C.rimStrong, shape).padding(22.dp),
                verticalArrangement = Arrangement.spacedBy(14.dp),
            ) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    StarMark(C.text, 14.dp); Spacer(Modifier.width(10.dp))
                    BasicText("Accounts", Modifier.weight(1f), style = textStyle(T.title, C.text, FontWeight.SemiBold, family = T.display))
                    IconTap(VcIcons.close, "Close") { onClose() }
                }
                Column(Modifier.verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(14.dp)) {
                    AccountsPage(onChanged = {}, say = { toast = it })
                }
                toast?.let { BasicText(it, style = textStyle(T.bodySm, C.text, FontWeight.Medium)) }
            }
        }
    }

    override fun onClose() { client.setScreen(parent) }
    /** Opened from the pause menu: the singleplayer world stays paused (PolyCompose's default is false). */
    override fun isPauseScreen(): Boolean = true
    override fun blurAlpha(): Float = appear.coerceIn(0f, 1f)
    override fun densityScale(): Float = dev.toprak.vesper.ui.VesperDensity.of(client, 0.85f)
    override val drawsControllerFocusRing: Boolean get() = false

    companion object {
        fun open(parent: Screen?) { val mc = Minecraft.getInstance(); mc.schedule { mc.setScreen(AccountsScreen(parent)) } }
    }
}
