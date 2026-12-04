//! Convert a Wayland drop into one PTY paste. File managers can offer both
//! plain text and a URI list; the native receiver prefers the latter.
pub fn paste(data: &[u8], uri_list: bool, alternate: bool, bracketed: bool) -> Vec<u8> {
    let mut out = Vec::new();
    if uri_list {
        let mut hostname = [0u8; 256];
        let host =
            if unsafe { libc::gethostname(hostname.as_mut_ptr().cast(), hostname.len()) } == 0 {
                hostname.split(|&b| b == 0).next().unwrap_or_default()
            } else {
                &[]
            };
        for uri in data.split(|&b| matches!(b, b'\r' | b'\n')) {
            let Some(item) = uri_argument(uri, host, alternate) else {
                continue;
            };
            if !out.is_empty() {
                out.push(b' ');
            }
            out.extend_from_slice(&item);
        }
    } else {
        out.extend_from_slice(data);
    }
    if out.is_empty() {
        return out;
    }
    // Strip terminal commands from external data. Preserve formatting in a
    // bracketed paste; ordinary terminal input uses carriage return for Enter.
    let mut bytes = Vec::with_capacity(out.len() + 12);
    if bracketed {
        bytes.extend_from_slice(b"\x1b[200~");
    }
    let mut iter = out.into_iter().peekable();
    while let Some(b) = iter.next() {
        match b {
            b'\r' if !bracketed && iter.peek() == Some(&b'\n') => {}
            b'\n' if !bracketed => bytes.push(b'\r'),
            b'\x08' | 0x7f if bracketed => bytes.push(b),
            b'\t' | b'\r' | b'\n' | 0x20..=0x7e | 0x80..=0xff => bytes.push(b),
            _ => {}
        }
    }
    if bracketed {
        bytes.extend_from_slice(b"\x1b[201~");
    }
    bytes
}

fn uri_argument(uri: &[u8], hostname: &[u8], alternate: bool) -> Option<Vec<u8>> {
    if uri.first() == Some(&b'#') || uri.iter().any(|b| b.is_ascii_control()) {
        return None;
    }
    let colon = uri.iter().position(|&b| b == b':')?;
    let scheme = &uri[..colon];
    if !scheme.first()?.is_ascii_alphabetic()
        || !scheme
            .iter()
            .all(|b| b.is_ascii_alphanumeric() || b"+-.".contains(b))
    {
        return None;
    }
    if !scheme.eq_ignore_ascii_case(b"file") {
        return Some(uri.to_vec());
    }
    let mut path = &uri[colon + 1..];
    if let Some(rest) = path.strip_prefix(b"//") {
        let slash = rest.iter().position(|&b| b == b'/')?;
        let host = &rest[..slash];
        if !host.is_empty()
            && !host.eq_ignore_ascii_case(b"localhost")
            && !host.eq_ignore_ascii_case(hostname)
        {
            return Some(uri.to_vec());
        }
        path = &rest[slash..];
    }
    if !path.starts_with(b"/") {
        return None;
    }
    let path = path.split(|&b| b == b'?' || b == b'#').next()?;
    let mut decoded = Vec::with_capacity(path.len() + 2);
    if !alternate {
        decoded.push(b'\'');
    }
    let mut iter = path.iter().copied();
    while let Some(b) = iter.next() {
        let b = if b == b'%' {
            let hi = char::from(iter.next()?).to_digit(16)?;
            let lo = char::from(iter.next()?).to_digit(16)?;
            (hi * 16 + lo) as u8
        } else {
            b
        };
        if b == 0 {
            return None;
        }
        if b == b'\'' && !alternate {
            decoded.extend_from_slice(b"'\\''");
        } else if b == b'\'' {
            decoded.extend_from_slice(b"\\'");
        } else {
            decoded.push(b);
        }
    }
    if !alternate {
        decoded.push(b'\'');
    }
    Some(decoded)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn paths_and_remote_urls_share_one_paste() {
        let uris=b"# comment\r\nfile:///tmp/a%20b\r\nfile://localhost/tmp/c%27d\nhttps://example.org/a%20b\n";
        assert_eq!(
            paste(uris, true, false, true),
            b"\x1b[200~'/tmp/a b' '/tmp/c'\\''d' https://example.org/a%20b\x1b[201~"
        );
        assert_eq!(
            paste(uris, true, true, false),
            b"/tmp/a b /tmp/c\\'d https://example.org/a%20b"
        );
        assert_eq!(
            uri_argument(b"file://host/tmp/%FF", b"HOST", true).unwrap(),
            b"/tmp/\xff"
        );
        assert_eq!(
            uri_argument(b"file://other/tmp/a", b"host", false).unwrap(),
            b"file://other/tmp/a"
        );
        assert!(paste(b"#\nfile:///tmp/%00\n", true, false, true).is_empty());
    }
    #[test]
    fn text_preserves_blank_lines_and_filters_pasted_controls() {
        let text = b"a\r\n\n\tb\x1b[201~\x03\x7f\n";
        assert_eq!(paste(text, false, false, false), b"a\r\r\tb[201~\r");
        assert_eq!(
            paste(text, false, false, true),
            b"\x1b[200~a\r\n\n\tb[201~\x7f\n\x1b[201~"
        );
    }
}
