package dev.toprak.vesper.vconfig

import dev.toprak.vesper.Vesper
import net.fabricmc.loader.api.FabricLoader
import net.minecraft.client.Minecraft
import net.minecraft.client.gui.screens.Screen

/**
 * Config screens that mods register for Mod Menu (Fabric entrypoint "modmenu", interface ModMenuApi). Read by
 * reflection straight from Fabric's entrypoints, so this works with or without Mod Menu installed. Factories
 * are only looked up here; a screen is built when the player opens it (building one bakes font glyphs, which
 * must happen in a render frame).
 */
object ModMenuScreens {
    class Entry(val modId: String, val name: String, val description: String?, val version: String?, val factory: Any)

    private val entries: Map<String, Entry> by lazy { scan() }

    fun all(): Collection<Entry> = entries.values
    fun has(modId: String) = modId in entries

    private fun scan(): Map<String, Entry> {
        val out = LinkedHashMap<String, Entry>()
        val fl = FabricLoader.getInstance()
        val containers = runCatching { fl.getEntrypointContainers("modmenu", Any::class.java) }.getOrElse {
            Vesper.log.info("VesperConfig: no ModMenu entrypoints readable ({})", it.toString()); emptyList()
        }
        for (c in containers) {
            val id = c.provider.metadata.id
            if (id == "vesper" || id == "oneconfig") continue
            runCatching {
                val api = c.entrypoint
                val apiIface = api.javaClass.interfaces.firstOrNull { it.name.endsWith("ModMenuApi") } ?: api.javaClass
                val factory = apiIface.getMethod("getModConfigScreenFactory").invoke(api)
                if (factory != null && !isNoop(factory)) {
                    val m = c.provider.metadata
                    out[id] = Entry(id, m.name, m.description.takeIf { it.isNotBlank() }, m.version.friendlyString, factory)
                }
                // factories a library provides for other mods (e.g. a config lib's dependants)
                @Suppress("UNCHECKED_CAST")
                val provided = apiIface.getMethod("getProvidedConfigScreenFactories").invoke(api) as? Map<String, Any?>
                provided?.forEach { (other, f) ->
                    if (f == null || other in out) return@forEach
                    val om = fl.getModContainer(other).orElse(null)?.metadata ?: return@forEach
                    out[other] = Entry(other, om.name, om.description.takeIf { it.isNotBlank() }, om.version.friendlyString, f)
                }
            }.onFailure { Vesper.log.debug("VesperConfig: ModMenu entrypoint of {} unreadable", id, it) }
        }
        Vesper.log.info("VesperConfig: {} mods with their own config screen (ModMenu API)", out.size)
        return out
    }

    /** ModMenuApi's default factory returns a lambda that gives null; we can only tell by trying, so trust it. */
    private fun isNoop(f: Any) = false

    fun create(modId: String, parent: Screen?): Screen? {
        val e = entries[modId] ?: return null
        return runCatching {
            // call through the public interface (lambda factories are hidden classes)
            val iface = generateSequence<Class<*>>(e.factory.javaClass) { it.superclass }.flatMap { it.interfaces.asSequence() }
                .firstOrNull { i -> i.methods.any { it.name == "create" && it.parameterCount == 1 } }
            val m = (iface ?: e.factory.javaClass).methods.first { it.name == "create" && it.parameterCount == 1 }
            m.invoke(e.factory, parent) as Screen?
        }.onFailure { Vesper.log.warn("VesperConfig: {}'s config screen failed to open", modId, it) }.getOrNull()
    }

    fun open(modId: String) {
        val mc = Minecraft.getInstance()
        mc.schedule {
            val parent = mc.screen
            val s = create(modId, parent)
            if (s != null) mc.setScreen(s)
        }
    }
}
