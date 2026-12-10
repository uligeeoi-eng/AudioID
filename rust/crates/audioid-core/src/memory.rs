//! Memory budget for compilation (00 §7.4): the user's RAM limit, clamped to what this device has.
//! Pure functions only; the platform reports the RAM size through `EngineConfig::total_ram_mb`.

/// Lowest limit that is ever applied, so a tiny setting cannot stall the queue.
pub const FLOOR_MB: u64 = 256;
/// The automatic budget never grows beyond this, because more memory adds no workers past the cap.
pub const AUTO_MAX_MB: u64 = 1024;
/// Working set of one compile job (decoder buffers plus fingerprint state; 00 §12, at most 40 MB).
pub const JOB_MB: u64 = 40;
/// Used when the platform does not report the device RAM.
pub const UNKNOWN_RAM_MB: u64 = 2048;

fn round_down(mb: u64, step: u64) -> u64 {
    mb / step * step
}

fn ram_or_default(total_ram_mb: u64) -> u64 {
    if total_ram_mb == 0 {
        UNKNOWN_RAM_MB
    } else {
        total_ram_mb
    }
}

/// Highest limit the user can choose: half of the device RAM, rounded down to 64 MB.
pub fn ceiling_mb(total_ram_mb: u64) -> u64 {
    round_down(ram_or_default(total_ram_mb) / 2, 64).max(FLOOR_MB)
}

/// Limit used while the setting is 0 (automatic): a quarter of the device RAM, within the bounds.
pub fn auto_mb(total_ram_mb: u64) -> u64 {
    round_down(ram_or_default(total_ram_mb) / 4, 64).clamp(FLOOR_MB, AUTO_MAX_MB)
}

/// Limit in MB for the stored setting: 0 means automatic, any other value is clamped to the range.
pub fn effective_mb(setting: i64, total_ram_mb: u64) -> u64 {
    if setting <= 0 {
        auto_mb(total_ram_mb)
    } else {
        (setting as u64).clamp(FLOOR_MB, ceiling_mb(total_ram_mb))
    }
}

/// How many compile workers the limit can hold at once: at most `wanted`, at least one.
pub fn worker_slots(limit_mb: u64, wanted: usize) -> usize {
    ((limit_mb / JOB_MB) as usize).min(wanted).max(1)
}

/// Bytes the read-ahead queue may hold: the limit minus the working set of the workers that run.
pub fn read_ahead_budget(limit_mb: u64, workers: usize) -> u64 {
    limit_mb.saturating_sub(workers as u64 * JOB_MB) * 1024 * 1024
}

#[cfg(test)]
mod read_ahead_tests {
    use super::*;

    #[test]
    fn read_ahead_gets_what_the_workers_do_not_need() {
        assert_eq!(read_ahead_budget(512, 4), (512 - 160) * 1024 * 1024);
        assert_eq!(read_ahead_budget(256, 1), (256 - 40) * 1024 * 1024);
        assert_eq!(read_ahead_budget(100, 4), 0, "never underflows");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ceiling_is_half_the_ram_in_64_mb_steps_with_a_floor() {
        assert_eq!(ceiling_mb(4096), 2048);
        assert_eq!(ceiling_mb(2048), 1024);
        assert_eq!(ceiling_mb(1000), 448);
        assert_eq!(ceiling_mb(512), 256);
        assert_eq!(ceiling_mb(0), 1024, "unknown RAM uses the 2 GB assumption");
    }

    #[test]
    fn automatic_budget_is_a_quarter_of_the_ram_within_bounds() {
        assert_eq!(auto_mb(2048), 512);
        assert_eq!(auto_mb(1024), 256);
        assert_eq!(auto_mb(8192), AUTO_MAX_MB);
        assert_eq!(auto_mb(512), FLOOR_MB);
    }

    #[test]
    fn stored_setting_zero_is_automatic_and_others_are_clamped() {
        assert_eq!(effective_mb(0, 4096), auto_mb(4096));
        assert_eq!(effective_mb(-5, 4096), auto_mb(4096));
        assert_eq!(effective_mb(100, 4096), FLOOR_MB);
        assert_eq!(effective_mb(800, 4096), 800);
        assert_eq!(effective_mb(9999, 4096), ceiling_mb(4096));
    }

    #[test]
    fn worker_count_follows_the_budget_and_never_drops_to_zero() {
        assert_eq!(
            worker_slots(256, 4),
            4,
            "256 MB holds six jobs, the setting caps at 4"
        );
        assert_eq!(worker_slots(160, 4), 4);
        assert_eq!(worker_slots(120, 4), 3);
        assert_eq!(worker_slots(40, 4), 1);
        assert_eq!(worker_slots(0, 4), 1);
        assert_eq!(worker_slots(1024, 1), 1);
    }
}
