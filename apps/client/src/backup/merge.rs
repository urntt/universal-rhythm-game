//! Non-destructive library recovery. Combine selected records without replacing device-local metadata.

use std::collections::BTreeMap;

use urg_playback::{Bookmark, SAME_BOOKMARK};

use super::*;

/// A candidate index. Hosts persist this only after confirmation and verification of the supplied originals.
#[derive(Debug, Serialize)]
pub struct Merge {
    /// The resulting records, including every local package.
    pub entries: Vec<Entry>,
    /// Number of newly added packages.
    pub added: usize,
    /// Number of packages that already existed on the receiving host.
    pub matched: usize,
    /// Number of imported managed packages that still need their source files.
    pub missing: usize,
    /// Number of bookmark positions newly contributed by the backup.
    pub bookmarks: usize,
    /// Number of previously unset difficulties receiving a visual correction.
    pub offsets: usize,
}

fn sizes(files: &[Original]) -> Result<BTreeMap<&String, u64>, Error> {
    let mut sizes = BTreeMap::new();
    for file in files {
        if !file.valid()
            || sizes
                .insert(&file.hash, file.bytes)
                .is_some_and(|old| old != file.bytes)
        {
            return Err(Error::Integrity);
        }
    }
    Ok(sizes)
}

/// Local files to check when a restore supplies only part of a package awaiting reselection.
/// Never scan the contents of unrelated packages or count these files as restored bytes.
///
/// # Errors
///
/// Returns an error for inconsistent sizes or invalid file metadata.
pub fn companion_files(local: &[Entry], originals: &[Original]) -> Result<Vec<Original>, Error> {
    if originals.is_empty() {
        return Ok(Vec::new());
    }
    let supplied = sizes(originals)?;
    let mut needed = BTreeMap::new();
    for entry in local.iter().filter(|entry| !entry.managed) {
        let files = &entry.package.files;
        if !files.iter().any(|file| supplied.contains_key(&file.hash)) {
            continue;
        }
        for file in files {
            let known = supplied
                .get(&file.hash)
                .copied()
                .or_else(|| needed.insert(&file.hash, file.bytes));
            if known.is_some_and(|size| size != file.bytes) {
                return Err(Error::Integrity);
            }
        }
    }
    needed
        .into_iter()
        .map(|(hash, bytes)| {
            let file = Original {
                hash: hash.clone(),
                bytes,
            };
            file.valid().then_some(file).ok_or(Error::Integrity)
        })
        .collect()
}

/// Combine the selected backup index with the current local index. Keep existing card metadata, visits,
/// selected difficulties and non-empty bookmark labels on conflicts. Fill unnamed positions from the backup.
/// Favorites and distinct positions are combined. Keep each local visual correction, filling only absent ones.
/// Include verified local files for incoming managed packages in `originals`, along with any files being
/// restored. A matching entry with an incomplete inventory must ask for the missing files again. Passing
/// no imported entries also works for a charts-only restore that reconnects previously restored records.
///
/// # Errors
///
/// Returns an error for invalid or incompatible metadata, conflicting file sizes or an oversized merged record.
pub fn merge(local: &[Entry], incoming: &[Entry], originals: &[Original]) -> Result<Merge, Error> {
    merge_with_companions(local, incoming, originals, &[])
}

/// Like [`merge`], also accepting verified [`companion_files`] for incomplete local packages.
/// A companion alone cannot promote a different temporary preview to a retained package.
///
/// # Errors
///
/// Returns the same errors as [`merge`], including inconsistent sizes for a companion.
pub fn merge_with_companions(
    local: &[Entry],
    incoming: &[Entry],
    originals: &[Original],
    companions: &[Original],
) -> Result<Merge, Error> {
    validate_entries(local)?;
    validate_entries(incoming)?;
    let retained = sizes(originals)?;
    let extra = sizes(companions)?;
    let mut entries = local.to_vec();
    let known: BTreeMap<_, _> = local.iter().enumerate().map(|(i, entry)| (&entry.card.id, i)).collect();
    let mut bookmarks = 0;
    let mut offsets = 0;
    let mut matched = 0;
    let mut missing = 0;
    for source in incoming {
        if let Some(&index) = known.get(&source.card.id) {
            let target = &mut entries[index];
            if target.package != source.package || target.ids != source.ids || target.card.format != source.card.format
            {
                return Err(Error::Index);
            }
            matched += 1;
            target.card.favorite |= source.card.favorite;
            let previous_offsets = target.visual_offsets_ms.len();
            for (id, &ms) in &source.visual_offsets_ms {
                target.visual_offsets_ms.entry(id.clone()).or_insert(ms);
            }
            offsets += target.visual_offsets_ms.len() - previous_offsets;
            for (id, &overrides) in &source.view_overrides {
                target
                    .view_overrides
                    .entry(id.clone())
                    .or_default()
                    .fill_missing(overrides);
            }
            for (id, list) in &source.marks {
                let current = target.marks.entry(id.clone()).or_default();
                bookmarks += union(current, list);
            }
            encode_entry(target)?;
        } else {
            offsets += source.visual_offsets_ms.len();
            bookmarks += source.marks.values().map(Vec::len).sum::<usize>();
            let mut entry = source.clone();
            entry.managed = false;
            entries.push(entry);
        }
    }
    let requested: BTreeSet<_> = incoming
        .iter()
        .filter(|entry| entry.managed)
        .map(|entry| &entry.card.id)
        .collect();
    for (index, entry) in entries.iter_mut().enumerate() {
        // The local index can outlive a file. Hosts check the local copies named by incoming managed
        // entries. We have no such inventory for unrelated or preview-only entries.
        let verify = requested.contains(&entry.card.id);
        if !entry.managed || verify {
            let reconnect = index < local.len()
                && !verify
                && !extra.is_empty()
                && entry.package.files.iter().any(|file| retained.contains_key(&file.hash));
            let mut complete = true;
            for file in &entry.package.files {
                let size = retained
                    .get(&file.hash)
                    .or_else(|| if reconnect { extra.get(&file.hash) } else { None });
                match size {
                    Some(&size) if size != file.bytes => return Err(Error::Integrity),
                    Some(_) => {}
                    None => complete = false,
                }
            }
            entry.managed = complete;
            if !complete && verify {
                missing += 1;
            }
        }
    }
    Ok(Merge {
        added: entries.len() - local.len(),
        entries,
        matched,
        missing,
        bookmarks,
        offsets,
    })
}

// Both inputs are already ordered and separated. A backup mark just before a local one must not displace it.
// Merge linearly so restoring many marks near the start of a song does not repeatedly shift the entire list.
fn union(local: &mut Vec<Bookmark>, incoming: &[Bookmark]) -> usize {
    let before = local.len();
    let mut merged = Vec::with_capacity(before + incoming.len());
    let mut cursor = 0;
    for mark in incoming {
        // Delay copying a local position until it can no longer match any incoming label.
        while cursor < before && mark.position - local[cursor].position > SAME_BOOKMARK {
            merged.push(local[cursor].clone());
            cursor += 1;
        }
        if cursor == before || local[cursor].position - mark.position > SAME_BOOKMARK {
            merged.push(mark.clone());
            continue;
        }
        // Both lists are strictly spaced by more than SAME_BOOKMARK, so at most two local
        // candidates can match. Prefer the earlier on ties, just like Bookmarks::add.
        let distance = (mark.position - local[cursor].position).abs();
        let nearer = local
            .get(cursor + 1)
            .is_some_and(|next| (next.position - mark.position).abs() < distance);
        let target = &mut local[cursor + usize::from(nearer)];
        if target.label.is_empty() {
            target.label.clone_from(&mark.label);
        }
    }
    merged.extend_from_slice(&local[cursor..]);
    *local = merged;
    local.len() - before
}
