package dev.toprak.vesper.dev

import androidx.compose.runtime.getValue
import androidx.compose.runtime.setValue
import java.util.concurrent.ConcurrentHashMap

/**
 * What the UI actually drew, for the test suite (only with -Dvesper.suite / -Dvesper.harness / -Dvesper.vctest).
 * A control reports the value it was composed with: "visual state" in the 0.5.1 tests means this, so a switch whose
 * model flipped but whose composable was skipped (the 0.5.0 VesperConfig bug) fails.
 */
object Probe {
    val on: Boolean = System.getProperty("vesper.suite") != null || System.getProperty("vesper.harness") != null || System.getProperty("vesper.vctest") != null
    /** Halo test: draw the page without its panels (same backdrop), so a ring outside a panel can be compared. */
    var hidePanels by androidx.compose.runtime.mutableStateOf(false)
    private val visual = ConcurrentHashMap<String, Any>()
    fun visual(key: String, value: Any) { if (on) visual[key] = value }
    fun visualOf(key: String): Any? = visual[key]
}
