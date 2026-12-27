package dev.mcrate.glass

import androidx.compose.ui.unit.IntSize
import org.junit.Assert.*
import org.junit.Test

class GeometryTest {
    @Test fun balancedUsesPhysicalPixelsAndStopsAfterUpperLod() {
        val levels = pyramidSizes(IntSize(1080, 2378), .75f, 17.6f * 2.625f)
        assertEquals(listOf(IntSize(810, 1784), IntSize(405, 892), IntSize(202, 446),
            IntSize(101, 223), IntSize(50, 111), IntSize(25, 55)), levels)
        assertEquals(listOf(IntSize(1, 1)), pyramidSizes(IntSize(1, 1), .5f, 24f))
        assertEquals(listOf(IntSize(401, 302)), pyramidSizes(IntSize(801, 603), .5f, 0f))
    }

    @Test fun continuousCornersAreMirroredAndRespectBudget() {
        val curve = cornerPoints(20f, .6f, 48f)
        assertEquals(32f, curve.first(), .001f)
        for (i in curve.indices) assertEquals(curve[i], curve[37-i], .001f)
        assertTrue(cornerPoints(20f, .6f, 0f).all { it == 0f })
        val capsule = cornerPoints(Float.POSITIVE_INFINITY, .6f, 30f)
        assertEquals(30f, capsule.first(), .001f)
        assertEquals(8.786797f, capsule[18], .001f)
        assertEquals(capsule[18], capsule[19], .001f)
    }
}
