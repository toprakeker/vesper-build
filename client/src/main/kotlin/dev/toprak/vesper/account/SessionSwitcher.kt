package dev.toprak.vesper.account

import com.mojang.authlib.minecraft.UserApiService
import com.mojang.authlib.yggdrasil.YggdrasilAuthenticationService
import dev.toprak.vesper.Vesper
import net.minecraft.util.Util
import net.minecraft.client.Minecraft
import net.minecraft.client.User
import net.minecraft.client.gui.screens.social.PlayerSocialManager
import net.minecraft.client.multiplayer.ProfileKeyPairManager
import net.minecraft.client.multiplayer.chat.report.ReportEnvironment
import net.minecraft.client.multiplayer.chat.report.ReportingContext
import java.util.Optional
import java.util.UUID
import java.util.concurrent.CompletableFuture

/**
 * Replaces the game's session the way Minecraft builds it at start-up (Minecraft's constructor, 1.21.11):
 * `user`, `userApiService` (chat/social/properties, bound to the token), `userPropertiesFuture`, `profileFuture`
 * (the profile with skin textures), `profileKeyPairManager` (chat-signing keys, needed to join servers that
 * enforce secure chat), `playerSocialManager` (block list) and `reportingContext`. Those fields are final in
 * vanilla; `vesper.accesswidener` makes them writable (an access widener, not a mixin: Fabric rewrites the
 * field flags at load, no code is injected). Joining a server uses `getUser()` for the session-server join, so
 * once these are swapped a multiplayer join authenticates as the new account.
 *
 * Tokens: only passed to authlib and the new User; never logged (log lines carry the name and uuid only).
 */
object SessionSwitcher {
    /** The session the game was launched with (the Vesper launcher's account), kept so it can be switched back to. */
    @Volatile var launchUser: User? = null
        private set

    fun init(mc: Minecraft) { if (launchUser == null) launchUser = mc.user }

    class Result(val ok: Boolean, val message: String)

    /** Switches to [account] on the client thread. Must not be called while in a world. */
    fun switchTo(mc: Minecraft, account: Account): Result {
        if (mc.level != null) return Result(false, "Leave the world first")
        val user: User = when (account.source) {
            Account.Source.LAUNCH -> launchUser ?: return Result(false, "The launch account isn't known")
            Account.Source.MODRINTH -> {
                if (account.expired) return Result(false, "This login has expired. Open the Vesper launcher to refresh it.")
                val t = account.token ?: return Result(false, "No token for this account")
                User(account.name, account.uuid, t.reveal(), Optional.empty(), Optional.empty())
            }
            Account.Source.OFFLINE -> User(account.name, account.uuid, "", Optional.empty(), Optional.empty())
        }
        val online = account.source != Account.Source.OFFLINE && user.accessToken.isNotEmpty() && !mc.isOfflineDeveloperMode
        return apply(mc, user, online)
    }

    fun apply(mc: Minecraft, user: User, online: Boolean): Result {
        val before = mc.user
        return runCatching {
            val api: UserApiService = if (!online) UserApiService.OFFLINE else runCatching {
                YggdrasilAuthenticationService(mc.proxy).createUserApiService(user.accessToken)
            }.getOrElse {
                Vesper.log.warn("Account switch: Minecraft services refused the session for {} ({}); continuing offline", user.name, it.javaClass.simpleName)
                UserApiService.OFFLINE
            }
            mc.user = user
            mc.userApiService = api
            mc.userPropertiesFuture = CompletableFuture.supplyAsync({
                runCatching { api.fetchProperties() }.getOrElse { UserApiService.OFFLINE_PROPERTIES }
            }, Util.nonCriticalIoPool())
            mc.profileFuture = if (!online) CompletableFuture.completedFuture(null)
                else CompletableFuture.supplyAsync({ mc.services().sessionService().fetchProfile(user.profileId, true) }, Util.nonCriticalIoPool())
            mc.profileKeyPairManager = if (!online) ProfileKeyPairManager.EMPTY_KEY_MANAGER
                else ProfileKeyPairManager.create(api, user, mc.gameDirectory.toPath())
            mc.playerSocialManager = PlayerSocialManager(mc, api)
            mc.reportingContext = ReportingContext.create(ReportEnvironment.local(), api)
            runCatching { org.polyfrost.compose.minecraft.mc.McPlayerFaces.invalidate() }
            Vesper.log.info("Account switch: now playing as {} ({}, {})", user.name, user.profileId, if (online) "online" else "offline")
            listeners.forEach { runCatching { it() } }
            Result(true, "Playing as ${user.name}")
        }.getOrElse {
            Vesper.log.error("Account switch to {} failed; keeping {}", user.name, before.name, it)
            runCatching { mc.user = before }
            Result(false, "Couldn't switch: ${it.javaClass.simpleName}")
        }
    }

    private val listeners = ArrayList<() -> Unit>()
    fun onSwitch(l: () -> Unit) { listeners += l }

    /** An offline test account (name-based UUID, like vanilla offline mode). Used by the headless tests. */
    fun offline(name: String) = Account(UUID.nameUUIDFromBytes("OfflinePlayer:$name".toByteArray()), name, Account.Source.OFFLINE, null, 0L)
}
