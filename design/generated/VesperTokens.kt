// Generated from design/tokens.json by vesper-tokens. Do not edit.
package dev.toprak.vesper.design

/**
 * Vesper design tokens, theme "vesper-glass" v2.
 * Colours: ARGB longs for `Color(Long)`. Radius/space: dp. Font size: sp.
 * Tracking: em. Durations: ms. Easing: cubic-bezier control points.
 * Springs: `spring(dampingRatio, stiffness)` with mass 1.
 */
@Suppress("unused")
object VesperTokens {
    const val THEME: String = "vesper-glass"
    const val VERSION: Int = 2

    object Colors {
        const val bg: Long = 0xFF10141BL
        const val bgDeep: Long = 0xFF0B0E13L
        const val surface: Long = 0xFF151A22L
        const val surfaceRaised: Long = 0xFF1A212CL
        const val surfaceHover: Long = 0xFF232A36L
        const val surfaceActive: Long = 0xFF2A3240L
        const val stroke: Long = 0xFF262E3AL
        const val strokeStrong: Long = 0xFF343D4CL
        const val text: Long = 0xFFF5F7FAL
        const val textMuted: Long = 0xFFA7ADB8L
        const val textSecondary: Long = 0xFF7C828DL
        const val textFaint: Long = 0xFF5C626CL
        const val accent: Long = 0xFF1F4DFFL
        const val accentHover: Long = 0xFF3D65FFL
        const val accentPressed: Long = 0xFF1739CCL
        const val accentSoft: Long = 0x291F4DFFL
        const val onAccent: Long = 0xFFFFFFFFL
        const val accentGlow: Long = 0x661F4DFFL
        const val link: Long = 0xFF5B66E8L
        const val linkHover: Long = 0xFF7A84F0L
        const val dusk: Long = 0xFF1E2A4AL
        const val duskGlow: Long = 0x331F4DFFL
        const val emberHorizon: Long = 0x1F5B66E8L
        const val glassFill: Long = 0xB81A212CL
        const val glassFillStrong: Long = 0xE6151A22L
        const val glassFillHover: Long = 0xCC232A36L
        const val glassRim: Long = 0x1FFFFFFFL
        const val glassRimStrong: Long = 0x33FFFFFFL
        const val glassHighlight: Long = 0x0DFFFFFFL
        const val shadow: Long = 0x73000000L
        const val shadowSoft: Long = 0x4D000000L
        const val scrim: Long = 0xB305070AL
        const val skeleton: Long = 0xFF232A36L
        const val skeletonShine: Long = 0xFF2E3644L
        const val success: Long = 0xFF3DD68CL
        const val warning: Long = 0xFFF5B544L
        const val danger: Long = 0xFFF0525CL
        const val focusRing: Long = 0xFF7C9BFFL
    }

    object Radius {
        const val xs: Float = 4f
        const val sm: Float = 8f
        const val md: Float = 10f
        const val lg: Float = 16f
        const val xl: Float = 28f
        const val xxl: Float = 32f
        const val pill: Float = 999f
    }

    object Space {
        const val xxs: Float = 2f
        const val xs: Float = 4f
        const val sm: Float = 8f
        const val md: Float = 12f
        const val lg: Float = 16f
        const val xl: Float = 24f
        const val xxl: Float = 32f
        const val xxxl: Float = 48f
        const val huge: Float = 64f
        const val giant: Float = 96f
    }

    object Font {
        object Family {
            const val display: String = "Poppins"
            const val ui: String = "Inter"
        }

        object Weight {
            const val light: Int = 300
            const val regular: Int = 400
            const val medium: Int = 500
            const val semibold: Int = 600
            const val bold: Int = 700
        }

        object Size {
            const val caption: Float = 12f
            const val bodySm: Float = 13f
            const val body: Float = 14f
            const val bodyLg: Float = 16f
            const val title: Float = 20f
            const val headline: Float = 28f
            const val display: Float = 44f
            const val wordmark: Float = 72f
        }

        object Tracking {
            const val wordmark: Float = 0.32f
            const val label: Float = 0.04f
            const val caps: Float = 0.12f
            const val body: Float = 0f
            const val display: Float = -0.02f
        }
    }

    object Motion {
        object Duration {
            const val instant: Int = 80
            const val fast: Int = 140
            const val base: Int = 220
            const val slow: Int = 360
            const val entrance: Int = 640
            const val shimmer: Int = 1400
        }

        object Easing {
            val standard: FloatArray = floatArrayOf(0.2f, 0f, 0f, 1f)
            val decelerate: FloatArray = floatArrayOf(0.05f, 0.7f, 0.1f, 1f)
            val accelerate: FloatArray = floatArrayOf(0.3f, 0f, 0.8f, 0.15f)
            val linear: FloatArray = floatArrayOf(0f, 0f, 1f, 1f)
        }

        object Spring {
            object Press {
                const val stiffness: Float = 1500f
                const val dampingRatio: Float = 0.7f
                const val settleMillis: Int = 181
            }

            object Hover {
                const val stiffness: Float = 400f
                const val dampingRatio: Float = 0.8f
                const val settleMillis: Int = 361
            }

            object Gentle {
                const val stiffness: Float = 200f
                const val dampingRatio: Float = 0.9f
                const val settleMillis: Int = 387
            }

            object Playful {
                const val stiffness: Float = 400f
                const val dampingRatio: Float = 0.55f
                const val settleMillis: Int = 462
            }

            object Page {
                const val stiffness: Float = 260f
                const val dampingRatio: Float = 1f
                const val settleMillis: Int = 461
            }
        }
    }

    object Shadow {
        object Panel {
            const val blur: Float = 64f
            const val offsetY: Float = 24f
            const val color: Long = 0x73000000L
        }

        object Card {
            const val blur: Float = 32f
            const val offsetY: Float = 12f
            const val color: Long = 0x4D000000L
        }

        object Button {
            const val blur: Float = 32f
            const val offsetY: Float = 12f
            const val color: Long = 0x991F4DFFL
        }

        object ButtonHover {
            const val blur: Float = 44f
            const val offsetY: Float = 16f
            const val color: Long = 0xBF1F4DFFL
        }
    }
}
