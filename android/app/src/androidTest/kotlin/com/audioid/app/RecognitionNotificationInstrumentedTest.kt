package com.audioid.app

import android.app.Notification
import androidx.test.core.app.ApplicationProvider
import androidx.test.ext.junit.runners.AndroidJUnit4
import com.audioid.app.notify.Channels
import com.audioid.app.notify.NotificationFactory
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test
import org.junit.runner.RunWith

/** D-22 on a real device: the recognition notification carries ONLY the file name, as its title (03 §9, §15). */
@RunWith(AndroidJUnit4::class)
class RecognitionNotificationInstrumentedTest {
    private val ctx = ApplicationProvider.getApplicationContext<android.content.Context>()

    @Test fun titleIsTheFileNameAndNothingElse() {
        Channels.ensure(ctx)
        val n = NotificationFactory(ctx).recognition("Track_01.mp3")
        val extras = n.extras
        assertEquals("Track_01.mp3", extras.getCharSequence(Notification.EXTRA_TITLE).toString())
        assertNull(extras.getCharSequence(Notification.EXTRA_TEXT))
        assertNull(extras.getCharSequence(Notification.EXTRA_SUB_TEXT))
        assertNull(extras.getCharSequence(Notification.EXTRA_BIG_TEXT))
        assertEquals(Channels.RECOGNITION, n.channelId)
    }
}
