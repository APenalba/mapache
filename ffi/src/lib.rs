uniffi::setup_scaffolding!();

#[uniffi::export]
pub fn core_version() -> String {
    trazada_core::version().into()
}
