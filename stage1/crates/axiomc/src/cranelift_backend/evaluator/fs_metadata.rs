pub(super) fn fs_metadata_values(metadata: Option<(bool, u64)>) -> (bool, i64) {
    // Native metadata uses a nonnegative signed length as its existence result.
    let length = metadata
        .filter(|(is_file, _)| *is_file)
        .and_then(|(_, length)| i64::try_from(length).ok());
    (length.is_some(), length.unwrap_or(-1))
}

#[cfg(test)]
mod fs_metadata_tests {
    use super::fs_metadata_values;

    #[test]
    fn checked_metadata_preserves_regular_lengths_and_rejects_overflow() {
        for (metadata, expected) in [
            (None, (false, -1)),
            (Some((false, 0)), (false, -1)),
            (Some((false, u64::MAX)), (false, -1)),
            (Some((true, 0)), (true, 0)),
            (Some((true, 64 * 1024 * 1024 + 1)), (true, 64 * 1024 * 1024 + 1)),
            (Some((true, i64::MAX as u64)), (true, i64::MAX)),
            (Some((true, i64::MAX as u64 + 1)), (false, -1)),
            (Some((true, u64::MAX)), (false, -1)),
        ] {
            assert_eq!(fs_metadata_values(metadata), expected, "metadata={metadata:?}");
        }
    }
}
