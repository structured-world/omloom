//! Names the request value that failed validation, so a form can mark it.
use super::Error;
use core::fmt;

/// One refused request value. It never repeats the submitted value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldViolation {
    /// Path of the value from the request root in protobuf field names, for
    /// example `write.changes[2].value`. Until the command boundary locates
    /// it, this holds the name of the field that the validator examined.
    pub path: String,
    pub reason: FieldReason,
}

/// Why a value was refused. The wire name is stable; the description is not.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldReason {
    Required,
    TooLong { bytes: usize },
    ControlCharacters,
    NotApplicable,
    WrongType,
    UnknownChoice,
    Duplicate,
    InvalidDate,
    OutOfRange { least: i64, most: i64 },
    NotPositive,
    Negative,
    InvalidAddress,
    InvalidCidr,
    InvalidZone,
    InvalidBroadcast,
    OutsideParent,
    InvalidDnsName,
    InvalidEmail,
    InvalidPhone,
    InvalidWebAddress,
    InvalidDigest,
    InvalidPathList,
    LocatorWithCredentials,
    InvalidReference,
    InvalidClaim,
}

impl FieldReason {
    /// The machine-readable identifier clients may branch on.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Required => "REQUIRED",
            Self::TooLong { .. } => "TOO_LONG",
            Self::ControlCharacters => "CONTROL_CHARACTERS",
            Self::NotApplicable => "NOT_APPLICABLE",
            Self::WrongType => "WRONG_TYPE",
            Self::UnknownChoice => "UNKNOWN_CHOICE",
            Self::Duplicate => "DUPLICATE",
            Self::InvalidDate => "INVALID_DATE",
            Self::OutOfRange { .. } => "OUT_OF_RANGE",
            Self::NotPositive => "NOT_POSITIVE",
            Self::Negative => "NEGATIVE",
            Self::InvalidAddress => "INVALID_ADDRESS",
            Self::InvalidCidr => "INVALID_CIDR",
            Self::InvalidZone => "INVALID_ZONE",
            Self::InvalidBroadcast => "INVALID_BROADCAST",
            Self::OutsideParent => "OUTSIDE_PARENT",
            Self::InvalidDnsName => "INVALID_DNS_NAME",
            Self::InvalidEmail => "INVALID_EMAIL",
            Self::InvalidPhone => "INVALID_PHONE",
            Self::InvalidWebAddress => "INVALID_WEB_ADDRESS",
            Self::InvalidDigest => "INVALID_DIGEST",
            Self::InvalidPathList => "INVALID_PATH_LIST",
            Self::LocatorWithCredentials => "LOCATOR_WITH_CREDENTIALS",
            Self::InvalidReference => "INVALID_REFERENCE",
            Self::InvalidClaim => "INVALID_CLAIM",
        }
    }
}

impl fmt::Display for FieldReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Required => "Enter a value.",
            Self::TooLong { bytes } => {
                return write!(f, "Shorten this value to at most {bytes} UTF-8 bytes.");
            }
            Self::ControlCharacters => "Remove line breaks and control characters.",
            Self::NotApplicable => "This field does not apply to the selected resource kind.",
            Self::WrongType => "This value has the wrong type for the field.",
            Self::UnknownChoice => "Choose one of the listed values.",
            Self::Duplicate => "This entry is repeated.",
            Self::InvalidDate => "Enter an existing date as YYYY-MM-DD.",
            Self::OutOfRange { least, most } => {
                return write!(f, "Enter a whole number from {least} to {most}.");
            }
            Self::NotPositive => "Enter a whole number greater than zero.",
            Self::Negative => "Enter zero or a greater whole number.",
            Self::InvalidAddress => {
                "Enter an IPv4 or IPv6 address, optionally with a prefix length."
            }
            Self::InvalidCidr => "Enter a network in CIDR form, such as 192.0.2.0/24.",
            Self::InvalidZone => "Enter a zone of at most 64 bytes for a link-local IPv6 address.",
            Self::InvalidBroadcast => {
                "Enter an IPv4 broadcast address that matches the address and prefix length."
            }
            Self::OutsideParent => "Choose a range inside the selected parent prefix.",
            Self::InvalidDnsName => "Enter a valid DNS name.",
            Self::InvalidEmail => "Enter a valid email address.",
            Self::InvalidPhone => "Enter an international phone number starting with +.",
            Self::InvalidWebAddress => {
                "Enter an http or https address without a user name or password."
            }
            Self::InvalidDigest => "Enter sha256: followed by 64 hexadecimal digits.",
            Self::InvalidPathList => {
                "Enter at most eight different paths, one per line, each at most 256 bytes."
            }
            Self::LocatorWithCredentials => "Remove user names, query parameters and fragments.",
            Self::InvalidReference => "Select an existing resource.",
            Self::InvalidClaim => "Correct the recorded value, its unit or its basis.",
        })
    }
}

impl Error {
    pub(super) fn field(name: impl Into<String>, reason: FieldReason) -> Self {
        Self::InvalidField(Box::new(FieldViolation {
            path: name.into(),
            reason,
        }))
    }

    /// Applies `locate` to a named field. Without a location the caller learns
    /// only that the request is invalid, never a wrong place in the form.
    pub(super) fn relocate(self, locate: impl FnOnce(&str) -> Option<String>) -> Self {
        match self {
            Self::InvalidField(mut violation) => match locate(&violation.path) {
                Some(path) => {
                    violation.path = path;
                    Self::InvalidField(violation)
                }
                None => Self::Invalid,
            },
            Self::Rejected(cause) => Self::Rejected(Box::new(cause.relocate(locate))),
            other => other,
        }
    }

    pub(super) fn within(self, parent: impl fmt::Display) -> Self {
        self.relocate(|path| Some(format!("{parent}.{path}")))
    }
}

#[cfg(test)]
mod tests;
