package dev.toprak.vesper

import org.polyfrost.oneconfig.api.config.v1.Config
import org.polyfrost.oneconfig.api.config.v1.annotations.Dropdown
import org.polyfrost.oneconfig.api.config.v1.annotations.Slider
import org.polyfrost.oneconfig.api.config.v1.annotations.Switch

/**
 * OneConfig page "Vesper" (Mods > Other). Stored as config/OneConfig/.../vesper.json by OneConfig.
 * Fields are read every time the title screen / Game Menu opens, so toggles apply on the next visit.
 */
object VesperConfig : Config("vesper.json", "Vesper", Category.OTHER) {

    @Switch(
        title = "Vesper main menu",
        description = "Replace the title screen with the Vesper menu. Off = vanilla title screen.",
    )
    var mainMenu: Boolean = true

    @Switch(
        title = "Always use Vesper main menu",
        description = "If another mod shows its own screen in place of the title screen (at start-up or when you " +
            "leave a world), Vesper's menu still opens. That screen stays one click away (Other menu).",
    )
    var alwaysVesperMenu: Boolean = true

    @Switch(
        title = "Vesper pause menu",
        description = "Replace the Game Menu (Esc in a world) with the Vesper pause menu. Off = vanilla Game Menu.",
    )
    var pauseMenu: Boolean = true

    @Switch(
        title = "Step aside for Poly+",
        description = "If Poly+ is installed and its own main menu or pause screen is on, leave that screen to Poly+.",
    )
    var deferToPolyPlus: Boolean = true

    @Switch(
        title = "Panorama parallax",
        description = "Let the background drift slightly with the mouse.",
    )
    var parallax: Boolean = true

    @Switch(
        title = "Blur the background",
        description = "Soften the panorama behind the menu. Off keeps the world sharp (like a lobby) and is cheaper to draw.",
    )
    var backgroundBlur: Boolean = false

    @Switch(
        title = "Reduce motion",
        description = "Cross-fades instead of springs and slides; static background.",
    )
    var reducedMotion: Boolean = false

    @Switch(
        title = "Live server status",
        description = "Ping the network cards while the menu is open (vanilla status ping, every 15 s).",
    )
    var livePing: Boolean = true

    @Switch(
        title = "Player on the menu",
        description = "Show your own player model (skin and cape) standing in the middle of the main menu.",
    )
    var playerModel: Boolean = true

    @Switch(
        title = "Music widget",
        description = "Show what your system is playing (Spotify, a browser...) on the menus, with play/pause and next. " +
            "Read locally (Windows media session, Linux MPRIS, macOS nowplaying-cli); hidden when nothing plays.",
    )
    var musicWidget: Boolean = true

    @Switch(
        title = "Vesper worlds screen",
        description = "Open the Vesper world list (search, sort, backup, folder) instead of the vanilla Select World screen.",
    )
    var worldsScreen: Boolean = true

    @Switch(
        title = "Vesper create world",
        description = "Use the Vesper Game / World / More layout for Create New World (vanilla logic underneath).",
    )
    var createWorldScreen: Boolean = true

    @Switch(
        title = "Vesper servers screen",
        description = "Open the Vesper server list (live status, LAN, direct connect) instead of the vanilla Multiplayer screen. Same servers.dat.",
    )
    var serversScreen: Boolean = true

    @Switch(
        title = "Vesper settings",
        description = "Open the Vesper settings hub instead of the vanilla Options screen. 'Classic options' stays one click away.",
    )
    var settingsScreen: Boolean = true

    @Switch(
        title = "Right Shift opens VesperConfig",
        description = "OneConfig's menu key (Right Shift unless you changed it) opens Vesper's own settings screen. " +
            "Off = it opens OneConfig's screen again. OneConfig's screen is always one click away (Classic OneConfig).",
    )
    var replaceOneConfigKey: Boolean = true

    // ---- motion blur (0.5.1): VesperConfig > Vesper > "Motion blur" tab, also the settings hub's Motion blur page

    @Switch(
        title = "Motion blur",
        description = "Blur the world while you move and turn. Stays off by itself while PolyBlur is installed and on.",
        category = "Motion blur",
    )
    var motionBlur: Boolean = false

    @Slider(
        title = "Strength",
        description = "How long the trail is (frame blend) or how long the exposure is (camera motion). Same look at 60 and 240 FPS.",
        category = "Motion blur", min = 0f, max = 100f, step = 1f,
    )
    var motionBlurStrength: Float = 50f

    @Dropdown(
        title = "Mode",
        description = "Frame blend: a short trail of earlier frames. Camera motion: a blur along the way the camera turns.",
        category = "Motion blur", options = ["Frame blend", "Camera motion"],
    )
    var motionBlurMode: Int = 0

    @Dropdown(
        title = "When",
        description = "Always, or only while the camera turns (none when you look still).",
        category = "Motion blur", options = ["Always", "Only while turning"],
    )
    var motionBlurWhen: Int = 0

    @Switch(
        title = "Keep the hand sharp",
        description = "Leave whatever doesn't move on screen (your held item) unblurred.",
        category = "Motion blur",
    )
    var motionBlurSharpHand: Boolean = true

    @Switch(
        title = "Blur behind menus",
        description = "Keep blurring the world while an inventory, chest or menu is open. Off = sharp under menus.",
        category = "Motion blur",
    )
    var motionBlurInMenus: Boolean = false
}
