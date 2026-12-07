package com.audioid.app.ui.components

import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import com.audioid.app.ui.model.TrackStatus

/** Status chip colours per 01 §8.1: new/duplicate neutral, queued/compiling accent, compiled ok, failed err, outdated warn. */
fun statusTone(s: TrackStatus): Tone = when (s) {
    TrackStatus.New, TrackStatus.Duplicate -> Tone.Neutral
    TrackStatus.Queued, TrackStatus.Compiling -> Tone.Accent
    TrackStatus.Compiled -> Tone.Ok
    TrackStatus.Failed -> Tone.Err
    TrackStatus.Outdated -> Tone.Warn
}

@Composable
fun StatusChip(status: TrackStatus, modifier: Modifier = Modifier) {
    Chip(rememberTexts().status(status), statusTone(status), modifier)
}
