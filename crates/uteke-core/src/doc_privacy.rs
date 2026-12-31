//! The privacy filter on document writes (#1880): the same modes as a memory
//! write (#1464), and what Uteke Cloud does with documents. The files of an
//! indexed skill are left as they are: their hash was reviewed.

use crate::Uteke;
use crate::error::Error;
use crate::memory::documents::Document;
use crate::privacy::{PrivacyConfig, RedactionCount};
use crate::redaction_flags::{
    carry_redaction_flags, has_mask, with_redaction_flags, without_redaction_flags,
};

/// A document that was created or replaced.
#[derive(Debug, Clone)]
pub struct DocWriteOutcome {
    pub id: String,
    /// The stored slug: a new slug that held a secret is masked.
    pub slug: String,
    /// The stored title.
    pub title: String,
    /// What the privacy filter masked (kinds and counts, never values).
    pub redactions: Vec<RedactionCount>,
}

/// A document that was edited.
#[derive(Debug, Clone)]
pub struct DocUpdateOutcome {
    pub document: Document,
    /// What the privacy filter masked (kinds and counts, never values).
    pub redactions: Vec<RedactionCount>,
}

impl DocWriteOutcome {
    /// What was masked, for a human: `github-token x1`. `None` when nothing was.
    pub fn redaction_summary(&self) -> Option<String> {
        crate::operations::summarize_redactions(&self.redactions)
    }
}

impl DocUpdateOutcome {
    /// See [`DocWriteOutcome::redaction_summary`].
    pub fn redaction_summary(&self) -> Option<String> {
        crate::operations::summarize_redactions(&self.redactions)
    }
}

/// The text fields of a document after the filter.
pub(crate) struct PreparedDoc {
    pub title: String,
    pub content: String,
    pub tags: Vec<String>,
    pub metadata: serde_json::Value,
    pub redactions: Vec<RedactionCount>,
}

/// Filter a whole document. Something masked is flagged in the metadata.
pub(crate) fn prepare(
    privacy: &PrivacyConfig,
    title: &str,
    content: &str,
    tags: &[&str],
    metadata: serde_json::Value,
) -> Result<PreparedDoc, Error> {
    // The title rides along as the first "tag" and is taken off again.
    let mut fields = vec![title];
    fields.extend_from_slice(tags);
    let p = privacy.prepare_with_tags(content, &fields, Some(metadata))?;
    let mut fields = p.tags.into_iter();
    Ok(PreparedDoc {
        title: fields.next().unwrap_or_default(),
        content: p.content,
        tags: fields.collect(),
        metadata: p.metadata.unwrap_or_default(),
        redactions: p.redactions,
    })
}

/// The metadata to write for an update when its flags have to change (`None`:
/// what the caller sent, if anything). Flags the caller wrote do not count.
fn flags(
    caller: Option<&serde_json::Value>,
    existing: &serde_json::Value,
    redactions: &[RedactionCount],
    still_masked: bool,
) -> Option<serde_json::Value> {
    let base = caller.unwrap_or(existing);
    if !redactions.is_empty() {
        return with_redaction_flags(Some(base.clone()), redactions);
    }
    if !still_masked {
        return without_redaction_flags(base);
    }
    let caller = caller?;
    let own = without_redaction_flags(caller);
    carry_redaction_flags(own.as_ref().unwrap_or(caller), existing).or(own)
}

impl Uteke {
    /// [`Uteke::doc_upsert_with_parent`], and what the privacy filter did.
    pub fn doc_upsert_detailed(
        &self,
        slug: &str,
        title: &str,
        content: &str,
        tags: &[&str],
        author: Option<&str>,
        parent_slug: Option<&str>,
    ) -> Result<DocWriteOutcome, Error> {
        // The slug of a document that exists is its key and stays; an import
        // keeps its slugs too, so that it can run again (as on Uteke Cloud).
        let is_new = self.store.get_document_by_slug(slug)?.is_none();
        let mut fields = vec![if is_new { slug } else { "" }];
        fields.extend_from_slice(tags);
        let p = prepare(
            &self.privacy_config,
            title,
            content,
            &fields,
            serde_json::Value::Null,
        )?;
        let (masked_slug, tags) = p.tags.split_first().expect("the slug went in first");
        let stored_slug = if is_new { masked_slug } else { slug };
        // Two secrets of one kind have the same mask: never replace the
        // document of the other one.
        if stored_slug != slug && self.store.get_document_by_slug(stored_slug)?.is_some() {
            return Err(Error::validation(format!(
                "the slug holds a secret, and a document '{stored_slug}' already exists: use another slug"
            )));
        }
        let parent_slug = match parent_slug {
            Some(ps) if self.store.get_document_by_slug(ps)?.is_none() => {
                Some(self.privacy_config.mask_note(ps))
            }
            ps => ps.map(str::to_string),
        };
        let tags: Vec<&str> = tags.iter().map(String::as_str).collect();
        let written = self.doc_upsert_full(
            stored_slug,
            &p.title,
            &p.content,
            &tags,
            author,
            parent_slug.as_deref(),
            false,
            "markdown",
            p.metadata,
        )?;
        Ok(DocWriteOutcome {
            redactions: p.redactions,
            ..written
        })
    }

    /// [`Uteke::doc_update`], and what the privacy filter did.
    pub fn doc_update_detailed(
        &self,
        id_or_slug: &str,
        title: Option<&str>,
        content: Option<&str>,
        tags: Option<&[String]>,
        metadata: Option<&serde_json::Value>,
    ) -> Result<Option<DocUpdateOutcome>, Error> {
        let Some(doc) = self.doc_get(id_or_slug)? else {
            return Ok(None);
        };
        let tag_refs: Vec<&str> = tags
            .unwrap_or_default()
            .iter()
            .map(String::as_str)
            .collect();
        let p = prepare(
            &self.privacy_config,
            title.unwrap_or_default(),
            content.unwrap_or_default(),
            &tag_refs,
            metadata.cloned().unwrap_or_default(),
        )?;
        let content = content.map(|_| p.content.as_str());
        let metadata = metadata.map(|_| &p.metadata);
        let title = title.map(|_| p.title.as_str());
        let tags = tags.map(|_| p.tags.as_slice());
        // The flags describe the document as it is after the update.
        let still_masked = [title.unwrap_or(&doc.title), content.unwrap_or(&doc.content)]
            .into_iter()
            .chain([doc.slug.as_str()])
            .chain(tags.unwrap_or(&doc.tags).iter().map(String::as_str))
            .any(has_mask)
            || has_mask(&metadata.unwrap_or(&doc.metadata).to_string());
        let flagged = flags(metadata, &doc.metadata, &p.redactions, still_masked);
        let updated =
            self.doc_update_filtered(&doc, title, content, tags, flagged.as_ref().or(metadata))?;
        Ok(updated.map(|document| DocUpdateOutcome {
            document,
            redactions: p.redactions,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::privacy::PrivacyMode;
    use crate::test_support::open_keyword;
    use serde_json::json;

    const MASK: &str = "[REDACTED:github-token]";

    fn token() -> String {
        format!("{}{}", "ghp_", "aB3dE5gH7jK9mN1pQ3rS5tU7vW9xY1zA3bC5")
    }

    fn open(mode: PrivacyMode) -> Uteke {
        let mut u = open_keyword();
        u.privacy_config.mode = mode;
        u
    }

    /// Everything the store holds, chunks included, as one text.
    fn dump(u: &Uteke) -> String {
        u.export_full().unwrap()
    }

    #[test]
    fn every_field_of_a_created_document_is_masked_before_it_is_stored() {
        let u = open(PrivacyMode::Redact);
        let t = token();
        let w = u
            .doc_upsert_detailed(
                &format!("notes-{t}"),
                &format!("Key {t}"),
                &format!("# Deploy\n\nuse {t} here"),
                &[&t],
                None,
                None,
            )
            .unwrap();
        assert!(!dump(&u).contains(&t));
        let d = u.doc_get(&w.slug).unwrap().unwrap();
        assert!(d.slug.contains(MASK) && d.title.contains(MASK));
        assert!(d.content.contains(MASK) && d.tags[0].contains(MASK));
        assert_eq!(d.metadata["redacted"], true);
        assert_eq!(w.redaction_summary().unwrap(), "github-token x4");
        assert_eq!(d.metadata["redactions"][0]["count"], 4);
    }

    #[test]
    fn an_update_is_masked_and_the_flags_follow_the_content() {
        let u = open(PrivacyMode::Redact);
        let t = token();
        u.doc_upsert("d", "D", "clean", &[], None).unwrap();
        assert_eq!(u.doc_get("d").unwrap().unwrap().metadata, json!(null));
        let edit = |title: Option<&str>, content: Option<&str>, meta: Option<serde_json::Value>| {
            u.doc_update_detailed("d", title, content, None, meta.as_ref())
                .unwrap()
                .unwrap()
        };
        let o = edit(Some(&t), Some(&t), Some(json!({"k": {"deep": t.clone()}})));
        assert_eq!(o.redaction_summary().unwrap(), "github-token x3");
        assert!(
            o.document.metadata["k"]["deep"]
                .as_str()
                .unwrap()
                .contains(MASK)
        );
        assert_eq!(o.document.metadata["redacted"], true);
        assert!(!dump(&u).contains(&t));
        // Other fields leave the masked content and its flags alone.
        let o = edit(Some("E"), None, Some(json!({"k": 1})));
        assert!(o.redactions.is_empty() && o.document.content.contains(MASK));
        assert_eq!(o.document.metadata["redacted"], true);
        // Clean content drops them.
        let o = edit(None, Some("clean again"), None);
        assert_eq!(o.document.metadata, json!({"k": 1}));
    }

    #[test]
    fn the_flags_follow_the_title_too() {
        let u = open(PrivacyMode::Redact);
        u.doc_upsert("d", &token(), "text", &[], None).unwrap();
        let edit = |title: Option<&str>, content: Option<&str>| {
            u.doc_update("d", title, content, None, None)
                .unwrap()
                .unwrap()
                .metadata
        };
        assert_eq!(edit(None, Some("new text"))["redacted"], true);
        assert_eq!(edit(Some("Clean"), None), json!({}));
    }

    #[test]
    fn a_masked_slug_can_be_a_parent_and_never_replaces_another_document() {
        let u = open(PrivacyMode::Redact);
        let t = token();
        let w = u
            .doc_upsert_detailed(&t, "one", "one", &[], None, None)
            .unwrap();
        u.doc_upsert_with_parent("child", "c", "c", &[], None, Some(&t))
            .unwrap();
        let other = t.replace("aB3dE5", "zZ9yY8");
        let e = u.doc_upsert(&other, "two", "two", &[], None).unwrap_err();
        assert!(e.to_string().contains("already exists") && !e.to_string().contains(&other));
        assert_eq!(u.doc_get(&w.slug).unwrap().unwrap().content, "one");
        let e = u
            .doc_upsert_with_parent("x", "x", "x", &[], None, Some(&format!("no-{t}")))
            .unwrap_err();
        assert!(!e.to_string().contains(&t), "{e}");
    }

    #[test]
    fn strict_refuses_every_field_and_stores_nothing() {
        let u = open(PrivacyMode::Strict);
        let t = token();
        u.doc_upsert("ok", "Ok", "clean", &["a"], None).unwrap();
        let before = dump(&u);
        let refused = |r: Result<(), Error>| {
            let e = r.unwrap_err();
            assert!(matches!(e, Error::SecretDetected { .. }), "{e}");
            assert!(!e.to_string().contains(&t));
        };
        for (slug, title, content, tag) in [
            (t.as_str(), "x", "x", "x"),
            ("n", t.as_str(), "x", "x"),
            ("n", "x", t.as_str(), "x"),
            ("n", "x", "x", t.as_str()),
        ] {
            refused(u.doc_upsert(slug, title, content, &[tag], None).map(drop));
        }
        refused(u.doc_update("ok", Some(&t), None, None, None).map(drop));
        refused(u.doc_update("ok", None, Some(&t), None, None).map(drop));
        refused(
            u.doc_update("ok", None, None, Some(std::slice::from_ref(&t)), None)
                .map(drop),
        );
        refused(
            u.doc_update("ok", None, None, None, Some(&json!({"a": [t.clone()]})))
                .map(drop),
        );
        let docs = |s: &str| -> Vec<String> {
            s.lines()
                .filter(|l| l.contains("\"type\":\"document\""))
                .map(str::to_string)
                .collect()
        };
        assert_eq!(docs(&before), docs(&dump(&u)));
    }

    #[test]
    fn off_stores_as_given_and_an_existing_slug_stays() {
        let mut u = open(PrivacyMode::Off);
        let t = token();
        u.doc_upsert(&t, "x", &t, &[], None).unwrap();
        assert_eq!(u.doc_get(&t).unwrap().unwrap().content, t);
        u.privacy_config.mode = PrivacyMode::Redact;
        let w = u
            .doc_upsert_detailed(&t, "x", "new", &[], None, None)
            .unwrap();
        assert_eq!(w.slug, t, "the same document, not a second one");
        assert_eq!(u.doc_list(None, 10).unwrap().len(), 1);
    }

    #[test]
    fn an_import_masks_documents_counts_them_and_can_run_again() {
        let t = token();
        let row = json!({"type": "document", "slug": "d", "title": "D",
            "content": format!("key {t}"), "tags": []})
        .to_string();
        let u = open(PrivacyMode::Redact);
        let r = u.import(&row, None).unwrap();
        assert_eq!((r.documents_imported, r.redacted), (1, 1), "{r:?}");
        assert!(!dump(&u).contains(&t));
        let r = u.import(&row, None).unwrap();
        assert_eq!(
            (r.documents_unchanged, r.documents_updated),
            (1, 0),
            "{r:?}"
        );

        let u = open(PrivacyMode::Strict);
        let r = u.import(&row, None).unwrap();
        assert_eq!(
            (r.documents_imported, r.rejected_secret, r.skipped),
            (0, 1, 1)
        );
        assert!(u.doc_get("d").unwrap().is_none());
    }
}
