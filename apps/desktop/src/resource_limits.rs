//! Process-local file descriptor headroom.
//!
//! Raises the inherited soft `RLIMIT_NOFILE` limit at startup before background
//! worker pools or child Git processes are spawned. Uses `rustix` (zero
//! `unsafe`), never lowers an existing or unlimited limit, and never modifies
//! the hard limit. Failure is nonfatal so restricted sandboxes keep running.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct NofileHeadroom {
    pub(crate) previous_soft: Option<u64>,
    pub(crate) current_soft: Option<u64>,
    pub(crate) hard: Option<u64>,
}

/// Raise the inherited soft descriptor limit before worker threads or child
/// Git processes start.
pub(crate) fn ensure_file_descriptor_headroom() -> std::io::Result<NofileHeadroom> {
    #[cfg(unix)]
    {
        use rustix::process::{Resource, getrlimit, setrlimit};
        let inherited = getrlimit(Resource::Nofile);
        raise_limit(inherited, |limit| {
            setrlimit(Resource::Nofile, limit).map_err(std::io::Error::from)
        })
    }
    #[cfg(not(unix))]
    {
        Ok(NofileHeadroom {
            previous_soft: None,
            current_soft: None,
            hard: None,
        })
    }
}

#[cfg(unix)]
fn raise_limit(
    inherited: rustix::process::Rlimit,
    mut set: impl FnMut(rustix::process::Rlimit) -> std::io::Result<()>,
) -> std::io::Result<NofileHeadroom> {
    let Some(current) = inherited.current else {
        return Ok(NofileHeadroom {
            previous_soft: None,
            current_soft: None,
            hard: inherited.maximum,
        });
    };
    let mut previous = current;
    let mut failure = None;
    // macOS can impose a kernel ceiling below an unlimited hard limit. Try
    // progressively smaller targets without reading or mutating sysctls.
    for desired in [8192, 4096, 2048, 1024] {
        let target = inherited.maximum.map_or(desired, |hard| hard.min(desired));
        if target <= current || target == previous {
            continue;
        }
        previous = target;
        match set(rustix::process::Rlimit {
            current: Some(target),
            maximum: inherited.maximum,
        }) {
            Ok(()) => {
                return Ok(NofileHeadroom {
                    previous_soft: Some(current),
                    current_soft: Some(target),
                    hard: inherited.maximum,
                });
            }
            Err(error) => failure = Some(error),
        }
    }
    match failure {
        Some(error) => Err(error),
        None => Ok(NofileHeadroom {
            previous_soft: Some(current),
            current_soft: Some(current),
            hard: inherited.maximum,
        }),
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use rustix::process::Rlimit;

    #[test]
    fn respects_hard_limit_without_touching_it() {
        let mut attempts = Vec::new();
        let report = raise_limit(
            Rlimit {
                current: Some(256),
                maximum: Some(3000),
            },
            |limit| {
                attempts.push((limit.current, limit.maximum));
                Ok(())
            },
        )
        .unwrap();
        assert_eq!(attempts, [(Some(3000), Some(3000))]);
        assert_eq!(
            report,
            NofileHeadroom {
                previous_soft: Some(256),
                current_soft: Some(3000),
                hard: Some(3000),
            }
        );
    }

    #[test]
    fn never_lowers_an_existing_or_unlimited_limit() {
        for current in [Some(65536), None] {
            let report = raise_limit(
                Rlimit {
                    current,
                    maximum: None,
                },
                |_| panic!("must not set limit"),
            )
            .unwrap();
            assert_eq!(report.previous_soft, current);
            assert_eq!(report.current_soft, current);
        }
    }

    #[test]
    fn falls_back_below_kernel_ceiling() {
        let mut attempts = Vec::new();
        let report = raise_limit(
            Rlimit {
                current: Some(256),
                maximum: None,
            },
            |limit| {
                let target = limit.current.unwrap();
                attempts.push(target);
                if target > 2048 {
                    Err(std::io::Error::from(std::io::ErrorKind::InvalidInput))
                } else {
                    Ok(())
                }
            },
        )
        .unwrap();
        assert_eq!(attempts, [8192, 4096, 2048]);
        assert_eq!(report.previous_soft, Some(256));
        assert_eq!(report.current_soft, Some(2048));
    }

    #[test]
    fn reports_denial_after_bounded_attempts() {
        let mut attempts = 0;
        let result = raise_limit(
            Rlimit {
                current: Some(256),
                maximum: Some(512),
            },
            |_| {
                attempts += 1;
                Err(std::io::Error::from(std::io::ErrorKind::PermissionDenied))
            },
        );
        assert_eq!(attempts, 1);
        assert_eq!(
            result.unwrap_err().kind(),
            std::io::ErrorKind::PermissionDenied
        );
    }
}
