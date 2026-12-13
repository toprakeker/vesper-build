package dev.toprak.vesper.dev

import dev.toprak.vesper.ScreenSwaps
import dev.toprak.vesper.Vesper
import dev.toprak.vesper.net.NetworkCards
import dev.toprak.vesper.ui.VesperMenuScreen
import dev.toprak.vesper.ui.create.VesperCreateWorldScreen
import net.minecraft.client.Minecraft
import net.minecraft.client.gui.screens.Screen
import net.minecraft.client.gui.screens.TitleScreen
import net.minecraft.client.multiplayer.ServerData
import net.minecraft.client.multiplayer.ServerList
import java.io.File

/**
 * The 0.5 test walk (-Dvesper.harness.suite=v5), run after the pause-menu steps, back on the main menu.
 * Each step prepares a state on the client thread, waits for it to settle, then hands the outside script a command
 * file `cmd-NN-name` (move X Y / click / key K / sleep S / shot NAME / probe NAME / trace NAME MS / burst NAME N);
 * the script answers with `done-NN-name`. `probe` asks for the hero's pose right now (pose-NAME.txt); `trace`
 * records the pose on every frame for MS milliseconds (trace-NAME.txt) while the script keeps moving the cursor.
 */
internal object V5 {
    private class Step(
        val name: String,
        val settleMs: Long = 1500,
        val timeoutMs: Long = 60_000,
        val prepare: (Minecraft) -> Unit = {},
        val ready: (Minecraft) -> Boolean = { true },
        val cmds: (Minecraft) -> List<String>,
    )

    private var idx = 0
    private var phase = 0
    private var at = 0L
    private var cmdFile = ""

    private fun home(mc: Minecraft): Screen = mc.screen as? VesperMenuScreen ?: VesperMenuScreen()

    private fun px(id: String): Pair<Int, Int>? = Harness.bounds(id)?.let { it.center.x.toInt() to it.center.y.toInt() }
    private fun move(id: String): List<String> = px(id)?.let { listOf("move ${it.first} ${it.second}") } ?: listOf("log missing $id")
    private fun clickOn(id: String, after: Double = 1.0) = move(id) + listOf("sleep 0.35", "click", "sleep $after")

    private val steps = listOf(
        Step("look", settleMs = 2500, ready = { it.screen is VesperMenuScreen && Harness.bounds("hero") != null }) { mc ->
            val r = Harness.bounds("hero")!!
            val w = mc.window.width; val h = mc.window.height
            val cx = r.center.x.toInt(); val eye = (r.top + r.height * 0.15f).toInt()
            val pts = linkedMapOf(
                "center" to (cx to eye),
                "left" to ((cx - w * 0.30).toInt().coerceAtLeast(4) to eye),
                "right" to ((cx + w * 0.30).toInt().coerceAtMost(w - 4) to eye),
                "up" to (cx to (h * 0.04).toInt()),
                "down" to (cx to (h * 0.97).toInt()),
                "upleft" to ((cx - w * 0.2).toInt() to (h * 0.08).toInt()),
            )
            buildList {
                for ((n, p) in pts) { add("move ${p.first} ${p.second}"); add("sleep 0.7"); add("probe $n"); add("shot look-$n") }
                // response: a cursor jump from the centre to the left, pose traced on every frame + a frame burst
                add("move $cx $eye"); add("sleep 0.8"); add("trace jump 700")
                val l = pts["left"]!!
                add("move ${l.first} ${l.second}"); add("burst look-jump 10"); add("sleep 0.5"); add("probe after-jump")
                // jitter: hold still and trace (a still cursor must give a still pose)
                add("trace still 600"); add("sleep 0.9")
            }
        },
        // GUI scale must not matter (the hero is laid out in Compose dp, the cursor in window pixels)
        Step("look-gs2", settleMs = 1500, prepare = { mc -> mc.options.guiScale().set(2); mc.resizeDisplay() }) { mc ->
            val r = Harness.bounds("hero")!!
            val w = mc.window.width
            val cx = r.center.x.toInt(); val eye = (r.top + r.height * 0.15f).toInt()
            listOf("move ${(cx - w * 0.3).toInt().coerceAtLeast(4)} $eye", "sleep 0.7", "probe left-gs2", "shot look-left-gs2",
                "move ${(cx + w * 0.3).toInt().coerceAtMost(w - 4)} $eye", "sleep 0.7", "probe right-gs2")
        },
        Step("classic", settleMs = 2000, prepare = { mc -> mc.options.guiScale().set(3); mc.resizeDisplay(); Vesper.openClassic(mc) },
            ready = { it.screen is TitleScreen && Harness.classicButtonGui != null }) { mc ->
            val (gx, gy) = Harness.classicButtonGui!!
            val s = mc.window.guiScale
            listOf("shot classic", "move ${(gx * s).toInt()} ${(gy * s).toInt()}", "sleep 0.6", "shot classic-hover", "click", "sleep 3", "shot classic-back")
        },
        Step("worlds", settleMs = 3000, prepare = { mc -> mc.setScreen(ScreenSwaps.worlds(home(mc))) },
            ready = { Harness.bounds("world-vesper-pause-test") != null || Harness.bounds("worlds-create") != null }) { _ ->
            clickOn("world-vesper-pause-test", 0.6) + listOf("shot worlds") + clickOn("world-delete") + listOf("shot worlds-delete")
        },
        // the dialog's buttons only exist once it is open: a step of its own
        Step("worlds-cancel", settleMs = 400) { _ -> clickOn("dialog-cancel", 0.8) + listOf("shot worlds-after-cancel") },
        Step("create-open", settleMs = 1500, prepare = { mc -> if (mc.screen !is dev.toprak.vesper.ui.worlds.VesperWorldsScreen) mc.setScreen(ScreenSwaps.worlds(home(mc))) }) { _ -> clickOn("worlds-create", 1.0) },
        Step("create", settleMs = 2500, timeoutMs = 90_000, ready = { it.screen is VesperCreateWorldScreen }) { _ ->
            listOf("shot create-game") + clickOn("create-tab-1") + listOf("shot create-world") + clickOn("create-tab-2") + listOf("shot create-more") +
                clickOn("page-back", 2.0) + listOf("shot create-cancelled")
        },
        Step("servers", settleMs = 9000, prepare = { mc ->
            val list = ServerList(mc).apply { load() }
            if ((0 until list.size()).none { list.get(it).ip.equals(NetworkCards.NETWORK, true) }) list.add(ServerData("Toprak Network", NetworkCards.NETWORK, ServerData.Type.OTHER), false)
            if ((0 until list.size()).none { list.get(it).ip == "127.0.0.1:25599" }) list.add(ServerData("Local test (nothing runs here)", "127.0.0.1:25599", ServerData.Type.OTHER), false)
            list.save()
            mc.setScreen(ScreenSwaps.servers(home(mc)))
        }) { _ ->
            clickOn("server-${NetworkCards.NETWORK}") + listOf("shot servers") +
                clickOn("servers-add", 1.2) + listOf("shot servers-add", "key Escape", "sleep 0.8") +
                clickOn("servers-direct", 1.2) + listOf("shot servers-direct", "key Escape", "sleep 0.8", "shot servers-after")
        },
        Step("settings", settleMs = 2500, prepare = { mc -> mc.setScreen(ScreenSwaps.settings(home(mc))) }) { _ ->
            clickOn("settings-video", 0.8) + listOf("shot settings-video") +
                clickOn("settings-audio", 0.8) + listOf("shot settings-audio") +
                clickOn("settings-controls", 0.8) + listOf("shot settings-controls") +
                clickOn("settings-vesper", 0.8) + listOf("shot settings-vesper") +
                clickOn("settings-other", 0.8) + listOf("shot settings-other") +
                clickOn("page-back", 2.0) + listOf("shot back-to-menu")
        },
    )

    /** Called every client tick by the harness in the "v5" step; true when the walk is over. */
    fun tick(mc: Minecraft): Boolean {
        val dir = Harness.dir() ?: return true
        servicePoseRequests(dir)
        val st = steps.getOrNull(idx) ?: run { Vesper.log.info("[harness] v5 walk done, screen={}", mc.screen?.let { it::class.java.simpleName }); return true }
        val now = System.currentTimeMillis()
        when (phase) {
            0 -> { runCatching { mc.toastManager.clear() }; runCatching { st.prepare(mc) }.onFailure { Vesper.log.error("[harness] v5 {} prepare failed", st.name, it) }; at = now; phase = 1 }
            1 -> {
                val ok = runCatching { st.ready(mc) }.getOrDefault(false)
                if (ok || now - at > st.timeoutMs) {
                    if (!ok) Vesper.log.warn("[harness] v5 {}: not ready after {} ms (screen={})", st.name, st.timeoutMs, mc.screen?.let { it::class.java.simpleName })
                    at = now; phase = 2
                }
            }
            2 -> if (now - at > st.settleMs) {
                val cmds = runCatching { st.cmds(mc) }.getOrElse { Vesper.log.error("[harness] v5 {} commands failed", st.name, it); emptyList() }
                cmdFile = String.format("%02d-%s", idx, st.name)
                File(dir, "cmd-$cmdFile").writeText(cmds.joinToString("\n", postfix = "\n"))
                Vesper.log.info("[harness] v5 {}: screen={} ({} commands)", st.name, mc.screen?.let { it::class.java.simpleName }, cmds.size)
                at = now; phase = 3
            }
            3 -> if (File(dir, "done-$cmdFile").exists() || now - at > 120_000) {
                Vesper.log.info("[harness] v5 {} done: screen={}", st.name, mc.screen?.let { it::class.java.name })
                idx++; phase = 0
            }
        }
        return false
    }

    private fun servicePoseRequests(dir: File) {
        dir.listFiles { f -> f.name.startsWith("probe-") }?.forEach { f ->
            val n = f.name.removePrefix("probe-")
            val p = Harness.pose
            File(dir, "pose-$n.txt").writeText(String.format(java.util.Locale.ROOT, "headYaw=%.2f headPitch=%.2f bodyYaw=%.2f\n", p[0], p[1], p[2]))
            Vesper.log.info("[harness] pose {}: headYaw={} headPitch={} bodyYaw={}", n, p[0], p[1], p[2])
            f.delete()
        }
        dir.listFiles { f -> f.name.startsWith("trace-") && !f.name.endsWith(".txt") }?.forEach { f ->
            val n = f.name.removePrefix("trace-")
            val ms = f.readText().trim().toLongOrNull() ?: 600
            f.delete()
            Harness.startTrace(ms)
            pendingTrace = n
        }
        val pt = pendingTrace
        if (pt != null && !Harness.tracing()) {
            File(dir, "trace-$pt.txt").writeText("ms headYaw headPitch bodyYaw\n" + Harness.takeTrace().joinToString("\n") + "\n")
            pendingTrace = null
        }
    }

    private var pendingTrace: String? = null
}
