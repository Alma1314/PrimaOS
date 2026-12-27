pub mod aarch64;
pub mod artifact_lock;
pub mod elf;
pub mod lint;

/// An explicitly requested short regression still exercises every case.
/// Invalid values never silently reduce acceptance coverage.
pub fn regression_rounds() -> Result<u32, String> {
    match std::env::var("PRIMA_TEST_ROUNDS") {
        Err(std::env::VarError::NotPresent) => Ok(2),
        Ok(value) if value == "2" => Ok(2),
        Ok(value) if value == "1" => Ok(1),
        _ => Err("PRIMA_TEST_ROUNDS must be 1 or 2".to_owned()),
    }
}
