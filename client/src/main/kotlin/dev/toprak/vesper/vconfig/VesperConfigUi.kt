package dev.toprak.vesper.vconfig

import dev.toprak.vesper.Vesper
import dev.toprak.vesper.account.SessionSwitcher
import net.fabricmc.fabric.api.client.command.v2.ClientCommandManager
import net.fabricmc.fabric.api.client.command.v2.ClientCommandRegistrationCallback
import net.fabricmc.fabric.api.client.event.lifecycle.v1.ClientLifecycleEvents
import net.fabricmc.loader.api.FabricLoader

/** Wiring for VesperConfig and the account switcher (called from [Vesper.onInitializeClient]). */
object VesperConfigUi {
    fun init() {
        if (!FabricLoader.getInstance().isModLoaded("oneconfig")) { Vesper.log.warn("VesperConfig: OneConfig isn't loaded; off"); return }
        OcHooks.init()
        ClientLifecycleEvents.CLIENT_STARTED.register { mc -> SessionSwitcher.init(mc) }
        runCatching {
            ClientCommandRegistrationCallback.EVENT.register { d, _ ->
                d.register(ClientCommandManager.literal("vesperconfig").executes { VcScreen.open(); 1 })
                d.register(ClientCommandManager.literal("vesperaccounts").executes { dev.toprak.vesper.account.AccountsScreen.open(null); 1 })
            }
        }.onFailure { Vesper.log.info("VesperConfig: client commands unavailable ({})", it.toString()) }
        VcHarness.init()
    }
}
