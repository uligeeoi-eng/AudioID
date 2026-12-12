package com.audioid.app.saf

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class SourceListingTest {
    @Test fun treePrefixOnlyForTreeDocuments() {
        assertEquals(
            "content://a/tree/p%3AMusic",
            treePrefix("content://a/tree/p%3AMusic/document/p%3AMusic%2F1.mp3"),
        )
        assertNull(treePrefix("content://a/document/42"))
    }

    @Test fun zeroInListingKeepsStoredValue() {
        val e = DocEntry("d", "1.mp3", size = 0, mtime = 0, mime = null)
        assertEquals(10L to 20L, mergeListed(10, 20, e))
    }

    @Test fun listedValuesWinWhenTheProviderGaveThem() {
        val e = DocEntry("d", "1.mp3", size = 99, mtime = 111, mime = "audio/mpeg")
        assertEquals(99L to 111L, mergeListed(10, 20, e))
    }
}
