package dev.toprak.vesper

import net.fabricmc.fabric.api.client.event.lifecycle.v1.ClientLifecycleEvents
import net.fabricmc.loader.api.FabricLoader
import java.nio.file.Files
import java.util.Properties

/**
 * One-time defaults for a fresh Vesper instance. Today: GUI scale 3 (Toprak's choice; vanilla's default is Auto,
 * which picks 4 on 1080p and makes every vanilla screen huge).
 *
 * Applied once, at client start (options are loaded by then): only when the player has not picked a scale
 * themselves (options.txt still says Auto = 0, which is also what a brand-new instance has). A flag in
 * `config/vesper-state.properties` records that the defaults ran, so a later choice of Auto (or anything else)
 * is never overridden.
 */
object FirstRun {
    private const val GUI_SCALE = 3
    private const val KEY = "defaultsApplied"

    private val file = FabricLoader.getInstance().configDir.resolve("vesper-state.properties")

    fun init() {
        ClientLifecycleEvents.CLIENT_STARTED.register { mc ->
            runCatching {
                val props = Properties()
                // a damaged state file (not text, half written) counts as "not run yet" and is rewritten below; before,
                // its read error skipped the defaults and logged a stack trace on every start
                if (Files.exists(file)) runCatching { Files.newInputStream(file).use { props.load(it) } }
                    .onFailure { Vesper.log.info("Vesper state file was unreadable ({}); starting it again", it.toString()); props.clear() }
                if (props.getProperty(KEY) == "true") return@runCatching
                val opt = mc.options.guiScale()
                // An instance imported from another launcher carries the player's own options.txt
                // (the launcher writes vesper-import.json next to the game dir): never override it.
                val imported = FabricLoader.getInstance().gameDir.toAbsolutePath().parent?.resolve("vesper-import.json")?.let { Files.exists(it) } == true
                if (imported) {
                    Vesper.log.info("First run: imported instance, GUI scale {} left as imported", opt.get())
                } else if (opt.get() == 0) {
                    opt.set(GUI_SCALE)
                    mc.options.save()
                    mc.resizeDisplay()
                    Vesper.log.info("First run: GUI scale set to {} (was Auto)", GUI_SCALE)
                } else {
                    Vesper.log.info("First run: GUI scale already chosen ({}), left alone", opt.get())
                }
                props.setProperty(KEY, "true")
                Files.createDirectories(file.parent)
                Files.newBufferedWriter(file).use { props.store(it, "Vesper one-time state (do not edit while the game runs)") }
            }.onFailure { Vesper.log.warn("Couldn't apply Vesper's first-run defaults", it) }
        }
    }
}
