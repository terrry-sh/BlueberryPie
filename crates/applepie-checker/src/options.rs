//! Public policy for the checked Python language profile.

use std::fmt;

use serde::Deserialize;

#[derive(Clone, Copy, Debug, Default, Eq, Hash, Ord, PartialEq, PartialOrd, Deserialize)]
#[serde(try_from = "String")]
pub enum PythonVersion {
    #[default]
    Py315,
}

impl PythonVersion {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Py315 => "3.15",
        }
    }
}

impl TryFrom<String> for PythonVersion {
    type Error = String;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        match value.as_str() {
            "3.15" => Ok(Self::Py315),
            _ => Err(format!(
                "unsupported Python version '{value}'; expected 3.15"
            )),
        }
    }
}

impl fmt::Display for PythonVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum InterfacePolicy {
    #[default]
    ReportAssumptions,
    RequireImplementations,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct AnalysisOptions {
    pub python_version: PythonVersion,
    pub interface_policy: InterfacePolicy,
}
