package dev.toprak.vesper.ui

import androidx.compose.animation.core.SpringSpec
import androidx.compose.animation.core.spring
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import dev.toprak.vesper.ui.gen.VesperDesign as D

/**
 * In-game view of the shared Vesper tokens (design/tokens.json, "vesper-glass" v2, the launcher's source of
 * truth too). Values come from the generated [D] object; this file only gives them in-game role names.
 *
 * Look: navy glass over a blurred, indigo-tinted world, one electric-blue accent for the primary action.
 * Style study: design/references/STYLE-NOTES.md.
 */
object VesperTokens {
    object Color_ {
        val bg: Color = D.Colors.bg
        val bgDeep: Color = D.Colors.bgDeep
        val surface: Color = D.Colors.surface
        val surfaceRaised: Color = D.Colors.surfaceRaised
        val surfaceHover: Color = D.Colors.surfaceHover
        val surfaceActive: Color = D.Colors.surfaceActive
        val stroke: Color = D.Colors.stroke
        val strokeStrong: Color = D.Colors.strokeStrong

        val glass: Color = D.Colors.glassFill
        val glassStrong: Color = D.Colors.glassFillStrong
        val glassHover: Color = D.Colors.glassFillHover
        val rim: Color = D.Colors.glassRim
        val rimStrong: Color = D.Colors.glassRimStrong
        val sheen: Color = D.Colors.glassHighlight
        val shadow: Color = D.Colors.shadow
        val shadowSoft: Color = D.Colors.shadowSoft
        val scrim: Color = D.Colors.scrim

        val text: Color = D.Colors.text
        val textMuted: Color = D.Colors.textMuted
        val textSecondary: Color = D.Colors.textSecondary
        val textFaint: Color = D.Colors.textFaint

        val accent: Color = D.Colors.accent
        val accentHover: Color = D.Colors.accentHover
        val accentPressed: Color = D.Colors.accentPressed
        val accentSoft: Color = D.Colors.accentSoft
        val accentGlow: Color = D.Colors.accentGlow
        val onAccent: Color = D.Colors.onAccent
        val link: Color = D.Colors.link

        /** World tint: deep navy pulled toward the accent hue (STYLE-NOTES §3: #0A0F24 @35-45%). */
        val tint: Color = D.Colors.dusk
        val haze: Color = D.Colors.duskGlow

        val focus: Color = D.Colors.focusRing
        val ok: Color = D.Colors.success
        val warn: Color = D.Colors.warning
        val danger: Color = D.Colors.danger
    }

    object Space {
        val xxs = D.Space.xxs.dp; val xs = D.Space.xs.dp; val sm = D.Space.sm.dp; val md = D.Space.md.dp
        val lg = D.Space.lg.dp; val xl = D.Space.xl.dp; val xxl = D.Space.xxl.dp; val xxxl = D.Space.xxxl.dp
        val huge = D.Space.huge.dp
    }

    object Radius {
        val xs = D.Radius.xs.dp
        /** buttons inside cards, icon wells */
        val sm = D.Radius.sm.dp
        /** buttons, fields, segmented track */
        val md = D.Radius.md.dp
        /** cards */
        val lg = D.Radius.lg.dp
        /** panels */
        val xl = D.Radius.xl.dp
        val xxl = D.Radius.xxl.dp
    }

    object Type {
        /** Inter ships inside PolyCompose (OFL): small UI text, captions, numbers. */
        private const val INTER = "assets/polycompose/fonts/inter/"
        val ui: FontFamily = runCatching {
            FontFamily(
                org.polyfrost.compose.text.Font(INTER + "Inter-Regular.ttf", FontWeight.Normal),
                org.polyfrost.compose.text.Font(INTER + "Inter-Medium.ttf", FontWeight.Medium),
                org.polyfrost.compose.text.Font(INTER + "Inter-SemiBold.ttf", FontWeight.SemiBold),
            )
        }.getOrDefault(FontFamily.Default)

        /** Poppins (OFL, bundled, same files as the launcher): wordmark, nav, titles, buttons. */
        private const val POPPINS = "assets/vesper/fonts/"
        val display: FontFamily = runCatching {
            FontFamily(
                org.polyfrost.compose.text.Font(POPPINS + "Poppins-Medium.ttf", FontWeight.Medium),
                org.polyfrost.compose.text.Font(POPPINS + "Poppins-SemiBold.ttf", FontWeight.SemiBold),
                org.polyfrost.compose.text.Font(POPPINS + "Poppins-Bold.ttf", FontWeight.Bold),
            )
        }.getOrDefault(ui)

        val caption = D.FontSize.caption.sp
        val bodySm = D.FontSize.bodySm.sp
        val body = D.FontSize.body.sp
        val bodyLg = D.FontSize.bodyLg.sp
        val title = D.FontSize.title.sp
        val headline = D.FontSize.headline.sp
        const val capsTracking = D.Tracking.caps
        const val displayTracking = D.Tracking.display
    }

    object Motion {
        private fun <T> of(s: D.Spring): SpringSpec<T> = spring(dampingRatio = s.dampingRatio, stiffness = s.stiffness)
        fun <T> hover(): SpringSpec<T> = of(D.Springs.hover)
        fun <T> press(): SpringSpec<T> = of(D.Springs.press)
        /** Entrances and things that travel (segment pill): critically damped, ~0.35 s. */
        fun <T> page(): SpringSpec<T> = of(D.Springs.page)
        /** Background drift: heavier than any UI spring, critically damped so it never wobbles. */
        fun <T> parallax(): SpringSpec<T> = spring(dampingRatio = 1f, stiffness = 50f)
        const val PARALLAX_RESPONSE_S = 0.9f
        const val STAGGER_MS = 50L
        const val PRESS_SCALE = 0.97f
    }
}
