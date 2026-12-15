use super::*;

impl Game<'_> {
    /// The profile jmath's operations dispatch on (`jmath::PLATFORM`), in the
    /// API's own type.
    pub(in crate::game) fn math_profile(&self) -> mod_api::MathProfile {
        selected_profile()
    }
}

fn selected_profile() -> mod_api::MathProfile {
    match dusk_core::jmath::PLATFORM {
        dusk_core::jmath::Platform::Aarch64 => mod_api::MathProfile::Aarch64Fma,
        dusk_core::jmath::Platform::Windows => mod_api::MathProfile::CorrectlyRounded,
        dusk_core::jmath::Platform::Libm => mod_api::MathProfile::LibmRounding,
    }
}

#[cfg(test)]
#[path = "math/tests.rs"]
mod tests;
