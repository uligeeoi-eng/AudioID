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

/** D-22 on a real device: the title is the app name, and the body text is ONLY the file name (03 §9, §15). */
@RunWith(AndroidJUnit4::class)
class RecognitionNotificationInstrumentedTest {
    private val ctx = ApplicationProvider.getApplicationContext<android.content.Context>()

    @Test fun titleIsAppNameAndTextIsTheFileNameAndNothingElse() {
        Channels.ensure(ctx)
        val n = NotificationFactory(ctx).recognition("Track_01.mp3")
        val extras = n.extras
        assertEquals(ctx.getString(R.string.app_name), extras.getCharSequence(Notification.EXTRA_TITLE).toString())
        assertEquals("Track_01.mp3", extras.getCharSequence(Notification.EXTRA_TEXT).toString())
        assertNull(extras.getCharSequence(Notification.EXTRA_SUB_TEXT))
        assertNull(extras.getCharSequence(Notification.EXTRA_BIG_TEXT))
        assertEquals(Channels.RECOGNITION, n.channelId)
    }
}
