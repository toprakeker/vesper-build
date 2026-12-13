package dev.toprak.vesper.vconfig

import androidx.compose.ui.graphics.ImageBitmap
import dev.toprak.vesper.Vesper
import net.fabricmc.loader.api.FabricLoader
import org.polyfrost.compose.backend.PolyImageBitmap
import org.polyfrost.compose.render.PolyBitmap
import org.polyfrost.oneconfig.api.config.v1.Config
import org.polyfrost.oneconfig.api.config.v1.ConfigManager
import org.polyfrost.oneconfig.api.config.v1.Tree
import org.polyfrost.oneconfig.api.toggle.v1.ModToggle
import java.nio.file.Files
import java.nio.file.Path
import java.util.concurrent.ConcurrentHashMap

/** One card in VesperConfig's mod list. */
class ModEntry(
    val id: String,
    val title: String,
    val category: String,
    val description: String?,
    val version: String?,
    val authors: String?,
    /** Fabric mod id the card belongs to (icon, ModMenu screen), when known. */
    val modId: String?,
    /** The config tree drawn by VesperConfig; null for entries that only open a screen. */
    val tree: Tree?,
    val kind: Kind,
    /** For [Kind.SCREEN] (and as a fallback): opens the mod's own screen. */
    val open: (() -> Unit)?,
    val toggle: ModToggle?,
    val iconHint: String?,
) {
    enum class Kind { ONECONFIG, COMPAT, HUD, SCREEN }
    val favoriteKey: String get() = id
}

/**
 * The mod list. Source of truth is OneConfig's own registry (`ConfigRegistry.modCardConfigs`, the exact list its
 * Mods page shows, including configs it converts from Cloth/YACL/MidnightLib and the HUD cards); if that internal
 * class changes, Vesper falls back to the public `ConfigManager.active().trees()`. Mods that only have a
 * ModMenu screen (no OneConfig tree) are added from Fabric's "modmenu" entrypoints and open their own screen.
 */
object Mods {
    private val hiddenIds = setOf("oneconfig.json", "themes.json", "oneconfig.builtin", "minecraft", "modmenu", "polycompose",
        "compose-bundle", "cloth-config", "midnightlib", "fzzy_config", "ukulib", "walksylib", "architectury", "vesper")

    fun list(): List<ModEntry> {
        val out = LinkedHashMap<String, ModEntry>()
        val fromRegistry = runCatching { fromRegistry() }.onFailure {
            Vesper.log.warn("VesperConfig: OneConfig's registry isn't readable ({}); using ConfigManager trees", it.toString())
        }.getOrNull()
        for (e in fromRegistry ?: fromTrees()) out.putIfAbsent(e.id, e)
        // non-OneConfig mods with a ModMenu config screen that OneConfig did not pick up
        val covered = out.values.mapNotNull { it.modId }.toHashSet() + out.keys
        for (s in ModMenuScreens.all()) {
            if (s.modId in covered || s.modId in hiddenIds) continue
            out[s.modId] = ModEntry(s.modId, s.name, "Other", s.description, s.version, null, s.modId, null,
                ModEntry.Kind.SCREEN, { ModMenuScreens.open(s.modId) }, null, null)
        }
        return out.values.sortedWith(compareBy({ it.title.lowercase() }))
    }

    private fun fromRegistry(): List<ModEntry> {
        val reg = org.polyfrost.oneconfig.internal.ui.api.ConfigRegistry
        return reg.modCardConfigs.mapNotNull { d ->
            val tree = (d as? org.polyfrost.oneconfig.internal.ui.api.TreeConfigData)?.tree
            val modId = (d as? org.polyfrost.oneconfig.internal.ui.api.TreeConfigData)?.modId
                ?: modIdFor(d.id) ?: modIdByName(Oc.text(d.title))
            val placeholder = tree != null && (tree.getMetadata<Any?>("ui_placeholder") == true || Oc.allProps(tree).isEmpty())
            val kind = when {
                tree == null && d.javaClass.name.contains("Hud", ignoreCase = true) -> ModEntry.Kind.HUD
                tree == null || placeholder -> ModEntry.Kind.SCREEN
                d.source.name == "Compat" -> ModEntry.Kind.COMPAT
                else -> ModEntry.Kind.ONECONFIG
            }
            val open: (() -> Unit)? = when {
                kind == ModEntry.Kind.SCREEN && modId != null && ModMenuScreens.has(modId) -> ({ ModMenuScreens.open(modId) })
                else -> d.onOpen
            }
            if (kind == ModEntry.Kind.SCREEN && open == null) return@mapNotNull null
            ModEntry(d.id, Oc.text(d.title), Oc.categoryName(d.category), d.description, d.version, d.authors, modId,
                tree.takeIf { !placeholder }, kind, open, runCatching { d.toggle }.getOrNull(), d.icon)
        }
    }

    private fun fromTrees(): List<ModEntry> = ConfigManager.active().trees().mapNotNull { t ->
        val id = t.id ?: return@mapNotNull null
        if (t.title == null || id.lowercase().removeSuffix(".json") in hiddenIds || id.lowercase() in hiddenIds) return@mapNotNull null
        if (t.getMetadata<Any?>("hidden").let { it != null && it != false }) return@mapNotNull null
        if (Oc.allProps(t).isEmpty()) return@mapNotNull null
        val cat = t.getMetadata<Any?>("category") as? Config.Category
        ModEntry(id, Oc.title(t), Oc.categoryName(cat), Oc.description(t), null, null, modIdFor(id), t, ModEntry.Kind.ONECONFIG, null, null,
            t.getMetadata<String>("icon_path"))
    }

    fun modIdFor(configId: String): String? {
        val fl = FabricLoader.getInstance()
        val base = configId.substringBeforeLast('.').substringBefore('/')
        return listOf(configId, base).firstOrNull { fl.isModLoaded(it) }
    }

    fun modIdByName(name: String): String? = FabricLoader.getInstance().allMods
        .firstOrNull { it.metadata.name.equals(name, ignoreCase = true) }?.metadata?.id

    /** Vesper's own settings tree (its OneConfig config), shown as the "Vesper" section. */
    fun vesperTree(): Tree? = runCatching { dev.toprak.vesper.VesperConfig.getTree() }.getOrNull()

    // -------------------------------------------------------------------------------- favourites

    /** Favourites are OneConfig's own list (shared with its Mods page); a Vesper file if that is unavailable. */
    fun isFavorite(id: String): Boolean = runCatching { org.polyfrost.oneconfig.internal.ui.api.ModFavorites.isFavorite(id) }
        .getOrElse { id in ownFavorites }

    fun toggleFavorite(id: String) {
        runCatching { org.polyfrost.oneconfig.internal.ui.api.ModFavorites.toggle(id) }.onFailure {
            if (!ownFavorites.remove(id)) ownFavorites += id
            runCatching { Files.write(ownFile(), ownFavorites) }
        }
    }

    private fun ownFile(): Path = FabricLoader.getInstance().configDir.resolve("vesper-favorite-mods.txt")
    private val ownFavorites: MutableSet<String> by lazy {
        runCatching { Files.readAllLines(ownFile()).filter { it.isNotBlank() }.toMutableSet() }.getOrElse { HashSet() }
    }

    // -------------------------------------------------------------------------------- icons

    private val icons = ConcurrentHashMap<String, Any>() // ImageBitmap or NONE
    private val NONE = Any()

    /** The mod's own icon (fabric.mod.json "icon"), decoded once, 64 px. Null when it has none. */
    fun icon(entry: ModEntry): ImageBitmap? {
        val key = entry.modId ?: entry.id
        val v = icons.getOrPut(key) { loadIcon(entry) ?: NONE }
        return v as? ImageBitmap
    }

    private fun loadIcon(entry: ModEntry): ImageBitmap? = runCatching {
        val bytes: ByteArray? = entry.modId?.let { id ->
            val c = FabricLoader.getInstance().getModContainer(id).orElse(null) ?: return@let null
            val p = c.metadata.getIconPath(64).orElse(null) ?: return@let null
            c.findPath(p).orElse(null)?.let { Files.readAllBytes(it) }
        } ?: entry.iconHint?.let { h ->
            val f = java.io.File(h)
            if (f.isFile) f.readBytes() else Mods::class.java.getResourceAsStream(if (h.startsWith("/")) h else "/$h")?.use { it.readBytes() }
        }
        bytes ?: return null
        runCatching { PolyBitmap.registerImageReaders() }
        val src = javax.imageio.ImageIO.read(java.io.ByteArrayInputStream(bytes)) ?: return null
        val side = 64
        val dst = java.awt.image.BufferedImage(side, side, java.awt.image.BufferedImage.TYPE_INT_ARGB)
        val g = dst.createGraphics()
        // pixel-art icons stay crisp when they are small; big icons get smooth downscaling
        val smooth = src.width > side
        g.setRenderingHint(java.awt.RenderingHints.KEY_INTERPOLATION,
            if (smooth) java.awt.RenderingHints.VALUE_INTERPOLATION_BILINEAR else java.awt.RenderingHints.VALUE_INTERPOLATION_NEAREST_NEIGHBOR)
        g.drawImage(src, 0, 0, side, side, null); g.dispose()
        PolyImageBitmap(PolyBitmap.fromAwt(dst))
    }.getOrNull()
}
