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
        assertEquals(curve[36], curve[37], .001f)
        for (i in 1..18) {
            assertTrue(curve[2*i] <= curve[2*i-2])
            assertTrue(curve[2*i+1] >= curve[2*i-1])
        }
        assertTrue(cornerPoints(20f, .6f, 0f).all { it == 0f })
        val capsule = cornerPoints(Float.POSITIVE_INFINITY, .6f, 30f)
        assertEquals(30f, capsule.first(), .001f)
        assertEquals(8.786797f, capsule[36], .001f)
        assertEquals(capsule[36], capsule[37], .001f)
    }
}
