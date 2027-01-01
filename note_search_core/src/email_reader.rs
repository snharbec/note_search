//! Reads emails saved as files: `.eml` (most mail clients), `.emlx` (Apple
//! Mail's own files) and `.msg` (Outlook). Used by `document_parser` to index
//! them.

use crate::document_parser::Metadata;
use mail_parser::decoders::html::html_to_text;
use mail_parser::MimeHeaders;
use std::error::Error;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use walkdir::WalkDir;

/// The mailboxes for junk and deleted mails, as [`mailbox_key`]s: in English
/// and German, as mail servers name them. German umlauts are left out, or the
/// letter without dots remains if the file system stores these separately.
const LEFT_OUT: [&str; 18] = [
    "junk",
    "junkmail",
    "junkemail",
    "spam",
    "bulkmail",
    "trash",
    "bin",
    "deletedmessages",
    "deleteditems",
    "papierkorb",
    "gelschteelemente",
    "geloschteelemente",
    "gelschteobjekte",
    "geloschteobjekte",
    "gelschtenachrichten",
    "geloschtenachrichten",
    "unerwnschtewerbung",
    "unerwunschtewerbung",
];

/// The mailbox `Junk E-Mail.mbox` as `junkemail`.
fn mailbox_key(directory: &str) -> String {
    directory
        .strip_suffix(".mbox")
        .unwrap_or(directory)
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

/// The emails below `dir`, without junk and deleted ones. An error if not all
/// of it can be read, as the missing ones would seem to be deleted.
pub(crate) fn mail_files(dir: &Path) -> Result<Vec<PathBuf>, Box<dyn Error>> {
    let entries = WalkDir::new(dir).into_iter().filter_entry(|e| {
        let left_out = || LEFT_OUT.contains(&mailbox_key(&e.file_name().to_string_lossy()).as_str());
        e.depth() == 0 || !e.file_type().is_dir() || !left_out()
    });
    let mut files = Vec::new();
    for entry in entries {
        match entry {
            Ok(entry) => {
                let extension = crate::document_parser::extension(entry.path());
                if entry.file_type().is_file() && matches!(extension.as_str(), "eml" | "emlx" | "msg") {
                    files.push(entry.into_path());
                }
            }
            // Moved by the mail program in the meantime.
            Err(e) if e.depth() > 0 && e.io_error().is_some_and(|e| e.kind() == ErrorKind::NotFound) => {}
            Err(e) if cfg!(target_os = "macos") && e.io_error().is_some_and(|e| e.kind() == ErrorKind::PermissionDenied) => {
                return Err(format!(
                    "{e}. Allow this program (or the terminal it runs in) Full Disk Access \
                     in System Settings > Privacy & Security"
                )
                .into())
            }
            Err(e) => return Err(e.into()),
        }
    }
    Ok(files)
}

/// Metadata and text of the email at `path`.
pub(crate) fn read(path: &Path, extension: &str) -> Result<(Metadata, String), Box<dyn Error>> {
    if extension == "msg" {
        Ok(read_outlook(&msg_parser::Outlook::from_path(path)?))
    } else {
        let bytes = std::fs::read(path)?;
        read_eml(if extension == "emlx" { emlx_message(&bytes)? } else { &bytes })
    }
}

/// An `.emlx` is the message, with its length in the line before and a
/// property list with Mail's own data after it.
fn emlx_message(bytes: &[u8]) -> Result<&[u8], Box<dyn Error>> {
    let end = bytes.iter().position(|b| *b == b'\n').ok_or("not an Apple Mail file")?;
    let length: usize = std::str::from_utf8(&bytes[..end])?.trim().parse()?;
    let message = &bytes[end + 1..];
    Ok(&message[..length.min(message.len())])
}

fn read_eml(bytes: &[u8]) -> Result<(Metadata, String), Box<dyn Error>> {
    let message = mail_parser::MessageParser::default()
        .parse(bytes)
        .ok_or("not an email")?;
    let people = |address: Option<&mail_parser::Address>| -> Vec<String> {
        address
            .into_iter()
            .flat_map(|a| a.iter())
            .flat_map(|a| person(a.name().unwrap_or(""), a.address().unwrap_or("")))
            .collect()
    };
    let mut metadata = Metadata::new();
    metadata.insert("from".to_string(), people(message.from()));
    metadata.insert("to".to_string(), people(message.to()));
    metadata.insert("cc".to_string(), people(message.cc()));
    metadata.insert("title".to_string(), message.subject().map(str::to_string).into_iter().collect());
    let date = message.date().map(|d| d.to_rfc3339());
    set_date(&mut metadata, date);
    let attachments = message
        .attachments()
        .filter_map(|a| a.attachment_name())
        .map(str::to_string)
        .collect();
    metadata.insert("attachments".to_string(), attachments);

    // The plain text version if there is one, else the HTML as text.
    let bodies: Vec<_> = (0..message.text_body_count())
        .filter_map(|i| message.body_text(i))
        .collect();
    Ok((metadata, bodies.join("\n\n")))
}

fn read_outlook(message: &msg_parser::Outlook) -> (Metadata, String) {
    let people = |list: &[msg_parser::Person]| -> Vec<String> {
        list.iter().flat_map(|p| person(&p.name, &p.email)).collect()
    };
    let mut metadata = Metadata::new();
    metadata.insert("from".to_string(), person(&message.sender.name, &message.sender.email));
    metadata.insert("to".to_string(), people(&message.to));
    metadata.insert("cc".to_string(), people(&message.cc));
    metadata.insert("title".to_string(), vec![message.subject.clone()]);
    // Sent mails may only have the time they were submitted.
    let date = [&message.message_delivery_time, &message.client_submit_time]
        .into_iter()
        .find(|d| !d.is_empty())
        .cloned();
    set_date(&mut metadata, date);
    let attachments = message
        .attachments
        .iter()
        .filter_map(|a| {
            [&a.long_file_name, &a.display_name, &a.file_name]
                .into_iter()
                .find(|name| !name.is_empty())
                .cloned()
        })
        .collect();
    metadata.insert("attachments".to_string(), attachments);

    let body = if !message.body.trim().is_empty() {
        message.body.clone()
    } else if !message.html.is_empty() {
        html_to_text(&message.html)
    } else {
        message.html_from_rtf().map(|html| html_to_text(&html)).unwrap_or_default()
    };
    (metadata, body)
}

/// Name and address as separate values, so either finds the mail. Outlook
/// may only know an internal Exchange id (`/O=...`), which is of no use.
fn person(name: &str, address: &str) -> Vec<String> {
    let name = name.trim().trim_matches(['\'', '"']);
    let address = address.trim().to_lowercase();
    let mut values = Vec::new();
    if !name.is_empty() && name.to_lowercase() != address {
        values.push(name.to_string());
    }
    if !address.is_empty() && !address.starts_with('/') {
        values.push(address);
    }
    values
}

/// A mail's date is when it was sent, not when it was exported.
fn set_date(metadata: &mut Metadata, date: Option<String>) {
    if let Some(date) = date {
        metadata.insert("created".to_string(), vec![date.clone()]);
        metadata.insert("updated".to_string(), vec![date]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EML: &str = "From: =?UTF-8?Q?J=C3=BCrgen_Andert?= <Juergen@Example.com>\r\n\
        To: \"Doe, Jane\" <jane@example.com>, team@example.com\r\n\
        Cc: Max <max@example.com>\r\n\
        Subject: Angebot =?ISO-8859-1?Q?f=FCr?= Antenne\r\n\
        Date: Tue, 3 Mar 2026 14:05:00 +0100\r\n\
        MIME-Version: 1.0\r\n\
        Content-Type: multipart/mixed; boundary=B\r\n\r\n\
        --B\r\nContent-Type: multipart/alternative; boundary=A\r\n\r\n\
        --A\r\nContent-Type: text/plain; charset=utf-8\r\n\r\nSee #42 and [[x]].\r\n\
        --A\r\nContent-Type: text/html\r\n\r\n<p>HTML version</p>\r\n--A--\r\n\
        --B\r\nContent-Type: application/pdf; name=\"offer.pdf\"\r\n\
        Content-Disposition: attachment; filename=\"offer.pdf\"\r\n\
        Content-Transfer-Encoding: base64\r\n\r\nAAAA\r\n--B--\r\n";

    #[test]
    fn test_eml() {
        let (metadata, body) = read_eml(EML.as_bytes()).unwrap();
        assert_eq!(metadata["from"], ["Jürgen Andert", "juergen@example.com"]);
        assert_eq!(metadata["to"], ["Doe, Jane", "jane@example.com", "team@example.com"]);
        assert_eq!(metadata["cc"], ["Max", "max@example.com"]);
        assert_eq!(metadata["title"], ["Angebot für Antenne"]);
        assert_eq!(metadata["created"], ["2026-03-03T14:05:00+01:00"]);
        assert_eq!(metadata["attachments"], ["offer.pdf"]);
        assert_eq!(body.trim(), "See #42 and [[x]].");
    }

    #[test]
    fn test_emlx() {
        let emlx = format!("{:<10}\n{EML}<?xml version=\"1.0\"?><plist><dict/></plist>\n", EML.len());
        assert_eq!(emlx_message(emlx.as_bytes()).unwrap(), EML.as_bytes());
        // Cut off, and no `.emlx` at all.
        assert_eq!(emlx_message(b"99\nSubject: x").unwrap(), b"Subject: x");
        assert!(emlx_message(EML.as_bytes()).is_err());
    }

    #[test]
    fn test_mailbox_key() {
        for name in ["Junk.mbox", "Junk E-Mail.mbox", "Deleted Messages.mbox", "Trash", "Gel\u{f6}schte Elemente.mbox",
            "Gelo\u{308}schte Elemente.mbox"]
        {
            assert!(LEFT_OUT.contains(&mailbox_key(name).as_str()), "{name}");
        }
        for name in ["INBOX.mbox", "Sent Messages.mbox", "Junkers.mbox", "Messages"] {
            assert!(!LEFT_OUT.contains(&mailbox_key(name).as_str()), "{name}");
        }
    }

    #[test]
    fn test_html_only_eml() {
        let eml = "Subject: x\r\nContent-Type: text/html\r\n\r\n\
            <html><head><style>p {color: red}</style></head><body><p>Hello &amp; bye</p></body></html>";
        let (_, body) = read_eml(eml.as_bytes()).unwrap();
        assert_eq!(body.trim(), "Hello & bye");
    }

    #[test]
    fn test_outlook() {
        let person = |name: &str, email: &str| serde_json::json!({"name": name, "email": email});
        let message: msg_parser::Outlook = serde_json::from_value(serde_json::json!({
            "headers": {"raw": "", "content_type": "", "date": "", "message_id": "", "reply_to": ""},
            "sender": person("Harbeck Stefan", "/O=CORP/CN=RECIPIENTS/CN=F9"),
            "to": [person("jane@example.com", "Jane@example.com")],
            "cc": [], "bcc": [],
            "subject": "RE: Offer",
            "body": "", "html": "<p>Fine with me</p>", "rtf_compressed": "",
            "message_class": "IPM.Note", "importance": 1, "sensitivity": 0,
            "client_submit_time": "2026-04-17T10:17:38Z", "message_delivery_time": "",
            "creation_time": "", "last_modification_time": "",
            "attachments": [], "named_properties": {},
        }))
        .unwrap();
        let (metadata, body) = read_outlook(&message);
        assert_eq!(metadata["from"], ["Harbeck Stefan"]);
        assert_eq!(metadata["to"], ["jane@example.com"]);
        assert_eq!(metadata["created"], ["2026-04-17T10:17:38Z"]);
        assert_eq!(body.trim(), "Fine with me");
    }
}
