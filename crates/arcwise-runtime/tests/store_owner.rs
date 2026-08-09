use arcwise_runtime::{StoreOwnerError, StoreOwnerLock};

#[test]
fn only_one_store_owner_holds_the_canonical_writer_lock() {
    let directory = tempfile::tempdir().into_valid();
    let lock_path = directory.path().join("runtime-owner.lock");
    let first = StoreOwnerLock::acquire(&lock_path).into_valid();
    let first_generation = first.metadata().generation.clone();

    let second = StoreOwnerLock::acquire(&lock_path);

    assert!(matches!(
        second,
        Err(StoreOwnerError::Busy {
            owner: Some(ref owner)
        }) if owner.generation == first_generation
    ));
    assert_eq!(first.metadata().process_id, std::process::id());
    drop(first);

    let replacement = StoreOwnerLock::acquire(&lock_path).into_valid();
    assert_ne!(replacement.metadata().generation, first_generation);
}

trait IntoValid<T> {
    fn into_valid(self) -> T;
}

impl<T, E: core::fmt::Debug> IntoValid<T> for Result<T, E> {
    fn into_valid(self) -> T {
        match self {
            Ok(value) => value,
            Err(error) => {
                eprintln!("unexpected error: {error:?}");
                std::process::abort();
            }
        }
    }
}
