pub(crate) mod ci_cache;
pub(crate) mod ci_fs;
pub(crate) mod ci_process;
#[cfg(feature = "ci")]
pub(crate) mod compiler_lint_jobs;

pub(crate) struct Payload<T>(pub(crate) T);
