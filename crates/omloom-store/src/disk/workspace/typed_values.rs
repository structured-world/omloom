//! Explicit syntax validation never proves delivery, registration or account control.
//! `name` is the field reported when the value is refused.
use super::*;
#[cfg(test)]
mod tests;

pub(super) fn dns_name(name: &str, value: &str) -> Result<()> {
    responsibility::bounded_value(name, value, 254)?;
    let refused = || Error::field(name, FieldReason::InvalidDnsName);
    // RFC 1034 section 3.1: an absolute name's final dot denotes the root label.
    let dns = value.strip_suffix('.').unwrap_or(value);
    let ascii = idna::domain_to_ascii_strict(dns).map_err(|_| refused())?;
    let ascii = ascii.as_str();
    if ascii.is_empty() || ascii.parse::<std::net::IpAddr>().is_ok() {
        return Err(refused());
    }
    // PSL parsing must not turn DNS syntax into a registration requirement:
    // private zones and public suffix nodes are valid DNS names too.
    structured_public_domains::lookup(ascii).ok_or_else(refused)?;
    Ok(())
}
pub(super) fn locator(name: &str, kind: i32, value: &str) -> Result<()> {
    responsibility::bounded_value(name, value, 512)?;
    let (valid, reason) = match api::LocatorKind::try_from(kind).map_err(|_| Error::Invalid)? {
        api::LocatorKind::Unspecified => return Ok(()),
        api::LocatorKind::Domain => return dns_name(name, value),
        api::LocatorKind::Email => (
            structured_email_address::is_smtp_mailbox(value),
            FieldReason::InvalidEmail,
        ),
        api::LocatorKind::Phone => (
            phonenumber::parse(None, value).is_ok_and(|number| {
                phonenumber::is_valid(&number)
                    && number.format().mode(phonenumber::Mode::E164).to_string() == value
            }),
            FieldReason::InvalidPhone,
        ),
        api::LocatorKind::Web => (
            url::Url::parse(value).is_ok_and(|url| {
                matches!(url.scheme(), "http" | "https")
                    && url.host_str().is_some()
                    && url.username().is_empty()
                    && url.password().is_none()
            }),
            FieldReason::InvalidWebAddress,
        ),
    };
    if valid {
        Ok(())
    } else {
        Err(Error::field(name, reason))
    }
}

pub(super) fn read_kind(row: &Properties, name: &str) -> Result<i32> {
    let kind = match row.get(name) {
        None | Some(Value::Null) => api::LocatorKind::Unspecified as i32,
        Some(Value::Int(value)) => i32::try_from(*value).map_err(|_| Error::Corrupt)?,
        _ => return Err(Error::Corrupt),
    };
    api::LocatorKind::try_from(kind).map_err(|_| Error::Corrupt)?;
    Ok(kind)
}
