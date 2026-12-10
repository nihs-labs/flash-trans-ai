//! SPEC-057 AC-057-18: the Windows backend does not set an ACL on the package folder of the Store build.

use super::*;
use crate::distribution::Distribution;

type Calls = Vec<(PathBuf, AclAccess)>;

fn plan(dist: Distribution, fail_bin: bool) -> (Result<(), String>, Calls) {
    let mut calls = Vec::new();
    let r = apply_acl_plan(
        dist,
        Path::new("/pkg/bin"),
        Path::new("/data/models"),
        Path::new("/data/scratch"),
        |p, a| {
            calls.push((p.to_path_buf(), a));
            if fail_bin && p == Path::new("/pkg/bin") {
                Err("access denied".into())
            } else {
                Ok(())
            }
        },
    );
    (r, calls)
}

#[test]
fn ac_057_18_store_build_sets_no_acl_on_the_package_folder() {
    let (r, calls) = plan(Distribution::Store, true);
    assert_eq!(
        r,
        Ok(()),
        "a package folder that cannot take an ACL is not an error"
    );
    assert_eq!(
        calls,
        vec![
            (PathBuf::from("/data/models"), AclAccess::ReadExecute),
            (PathBuf::from("/data/scratch"), AclAccess::All),
        ]
    );
}

#[test]
fn ac_057_18_direct_build_still_sets_the_acl_and_a_failure_is_an_error() {
    let (r, calls) = plan(Distribution::Direct, false);
    assert_eq!(r, Ok(()));
    assert_eq!(calls.len(), 3);
    assert_eq!(
        calls[0],
        (PathBuf::from("/pkg/bin"), AclAccess::ReadExecute)
    );
    let (r, calls) = plan(Distribution::Direct, true);
    assert_eq!(r, Err("access denied".to_string()));
    assert_eq!(calls.len(), 1, "stops at the first failure like before");
}
