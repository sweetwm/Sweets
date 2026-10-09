use super::ScanoutError;

pub(super) fn admit<T>(
    result: Result<T, ScanoutError>,
    restore: impl FnOnce() -> std::io::Result<()>,
) -> Result<T, ScanoutError> {
    match result {
        Ok(output) => Ok(output),
        Err(source) => match restore() {
            Ok(()) if matches!(&source, ScanoutError::Hdr(_)) => Err(source),
            Ok(()) => Err(ScanoutError::Hdr(Box::new(source))),
            Err(rollback) => Err(ScanoutError::HdrRollback {
                source: Box::new(source),
                rollback,
            }),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::Cell, io};

    #[test]
    fn admission_restores_on_failure_and_keeps_both_rollback_errors() {
        for operation in ["connector", "gamma", "swapchain", "first frame"] {
            let restored = Cell::new(false);
            let result: Result<(), _> = admit(
                Err(ScanoutError::Hdr(Box::new(io::Error::other(operation)))),
                || {
                    restored.set(true);
                    Ok(())
                },
            );
            assert!(restored.get());
            assert!(
                result
                    .expect_err("refused admission")
                    .to_string()
                    .contains(operation)
            );
        }
        let result: Result<(), _> = admit(
            Err(ScanoutError::Hdr(Box::new(io::Error::other("first frame")))),
            || Err(io::Error::other("connector restore")),
        );
        let error = result.expect_err("rollback failed");
        assert!(matches!(error, ScanoutError::HdrRollback { .. }));
        assert!(error.to_string().contains("first frame"));
        assert!(error.to_string().contains("connector restore"));
        assert_eq!(
            admit(Ok(42), || Err(io::Error::other("must not restore success"))).expect("accepted"),
            42
        );
    }
}
