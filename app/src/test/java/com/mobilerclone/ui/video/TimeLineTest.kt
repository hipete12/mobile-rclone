package com.mobilerclone.ui.video

import org.junit.Assert.assertEquals
import org.junit.Test

class TimeLineTest {
    @Test
    fun `clock shows hours only when there are any`() {
        assertEquals("0:00", formatClock(-5))
        assertEquals("4:05", formatClock(245_999))
        assertEquals("1:02:03", formatClock(3_723_000))
    }

    @Test
    fun `loaded parts that touch are drawn as one`() {
        assertEquals(
            listOf(0f..0.5f, 0.7f..0.9f),
            merge(listOf(0.7f..0.9f, 0.2f..0.5f, 0f..0.2f, 0.3f..0.4f, 0.6f..0.6f))
        )
        assertEquals(emptyList<ClosedFloatingPointRange<Float>>(), merge(emptyList()))
    }
}
