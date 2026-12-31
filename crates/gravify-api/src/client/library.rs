//! The desktop bridge has reverse and MovePin, the reviewed HTTP operations do not.
//! See docs/spec/api-requests.md, "Sidebar ordering and rootlist moves".
use super::*;

impl SpotifyClient {
    pub async fn ordered_library(
        &self,
        query: &LibraryQuery,
        reverse: bool,
        pins: &[Uri],
    ) -> Result<LibraryPage, ApiError> {
        let reverse = reverse && query.order != Some(LibrarySortOrder::Custom);
        if !reverse && (pins.is_empty() || query.cursor.offset >= 50) {
            return self.library(query).await;
        }
        let (start, limit) = (query.cursor.offset, query.cursor.limit);
        if limit == 0 {
            return Err(ApiError::InvalidInput("empty library page".into()));
        }
        let mut window = query.clone();
        // Expanded descendants must travel with their parent, including across page boundaries.
        let tree = reverse && !query.expanded_folders.is_empty();
        window.cursor = PageCursor::first(if tree { 50_000 } else { limit.max(50) });
        // What is gone counts until everything has its place.
        let mut page = self.library_places(&window).await?;
        let end = start.saturating_add(limit).min(page.total_count);
        let complete = page.total_count == page.items.len() as u64;
        if tree && !complete {
            return Err(ApiError::Decode("incomplete expanded library".into()));
        }
        if start >= end {
            page.items.clear();
            page.next_cursor = None;
            return Ok(page);
        }
        if complete {
            siblings(&mut page.items, reverse, pins);
            page.items = page.items.drain(start as usize..end as usize).collect();
        } else {
            let pinned = page.items.iter().take_while(|i| i.pinned).count() as u64;
            if pinned == page.items.len() as u64 {
                return Err(ApiError::Decode("incomplete pin prefix".into()));
            }
            siblings(&mut page.items[..pinned as usize], false, pins);
            let mut result = page.items[start.min(pinned) as usize..end.min(pinned) as usize].to_vec();
            let from = start.max(pinned);
            if from < end {
                // Reflect the whole requested interval, never reverse each 50-row page in isolation.
                let offset = if reverse { page.total_count - end + pinned } else { from };
                let length = end - from;
                let mut items = if offset + length <= page.items.len() as u64 {
                    page.items.drain(offset as usize..(offset + length) as usize).collect()
                } else {
                    window.cursor = PageCursor::new(offset, length);
                    let tail = self.library_places(&window).await?;
                    if tail.total_count != page.total_count || tail.items.len() as u64 != length {
                        return Err(ApiError::Decode("library changed during pagination".into()));
                    }
                    tail.items
                };
                if reverse {
                    items.reverse();
                }
                result.extend(items);
            }
            page.items = result;
        }
        parsers::drop_gone(&mut page.items);
        page.next_cursor = (end < page.total_count).then(|| PageCursor::new(end, limit));
        Ok(page)
    }

    /// Move whole folder ranges. Use the server's named start marker and revision, never a
    /// display URI as a rootlist row. A sibling after a folder follows its end marker.
    pub async fn move_library_items(
        &self,
        username: &str,
        items: &[Uri],
        folder: Option<&Uri>,
        at: &RootlistPosition,
    ) -> Result<(), ApiError> {
        if items.is_empty() {
            return Ok(());
        }
        let user = strip_user_prefix(username);
        let path = format!("/playlist/v2/user/{}/rootlist?format=json", encode_segment(user));
        let root = self.spclient_get_json(&path).await?;
        let body = movement(&root, items, folder, at)?;
        self.rootlist_changes(user, &body).await
    }
}

fn siblings(items: &mut [LibraryItem], reverse: bool, pins: &[Uri]) {
    if items.len() < 2 {
        return;
    }
    // Preorder input. Reversing a run of siblings must never detach their children.
    let mut roots = Vec::new();
    let mut children = vec![Vec::new(); items.len()];
    let mut parents: Vec<usize> = Vec::new();
    for (i, row) in items.iter().enumerate() {
        parents.truncate(row.folder_depth as usize);
        if let Some(parent) = parents.last() {
            children[*parent].push(i);
        } else {
            roots.push(i);
        }
        parents.push(i);
    }
    let prefix = roots.iter().take_while(|i| items[**i].pinned).count();
    if !pins.is_empty() {
        roots[..prefix].sort_by_key(|i| pins.iter().position(|u| *u == items[*i].uri).unwrap_or(usize::MAX));
    }
    if reverse {
        roots[prefix..].reverse();
    }
    let mut order = Vec::with_capacity(items.len());
    roots.reverse();
    while let Some(i) = roots.pop() {
        order.push(std::mem::take(&mut items[i]));
        if !reverse {
            children[i].reverse();
        }
        roots.append(&mut children[i]);
    }
    for (to, from) in items.iter_mut().zip(order) {
        *to = from;
    }
}

fn movement(root: &Value, items: &[Uri], folder: Option<&Uri>, at: &RootlistPosition) -> Result<Value, ApiError> {
    let invalid = || ApiError::InvalidInput("invalid rootlist move".into());
    let revision = root.get("revision").and_then(Value::as_str).filter(|s| !s.is_empty()).ok_or_else(invalid)?;
    let rows = root.pointer("/contents/items").and_then(Value::as_array).ok_or_else(invalid)?;
    let links = rows
        .iter()
        .map(|row| row.get("uri").and_then(Value::as_str).ok_or_else(invalid))
        .collect::<Result<Vec<_>, _>>()?;
    let mut ranges = std::collections::HashMap::new();
    let mut stack = Vec::new();
    for (i, link) in links.iter().enumerate() {
        if let Some(start) = link.strip_prefix("spotify:start-group:") {
            let hash = start.split(':').next().filter(|s| !s.is_empty()).ok_or_else(invalid)?;
            stack.push((hash, i));
        } else if let Some(end) = link.strip_prefix("spotify:end-group:") {
            let (hash, begin) = stack.pop().ok_or_else(invalid)?;
            if hash != end || ranges.insert(hash, begin..i + 1).is_some() {
                return Err(invalid());
            }
        }
    }
    if !stack.is_empty() {
        return Err(invalid());
    }
    let locate = |u: &Uri| match u.kind() {
        UriKind::Folder => ranges.get(u.folder_hash().ok_or_else(invalid)?).cloned().ok_or_else(invalid),
        UriKind::Playlist => links.iter().position(|s| *s == u.as_str()).map(|i| i..i + 1).ok_or_else(invalid),
        _ => Err(invalid()),
    };
    let mut mov = Map::new();
    let mut anchor = None;
    let marker = match at {
        RootlistPosition::Top | RootlistPosition::Bottom if folder.is_some() => {
            let f = folder.unwrap();
            if f.kind() != UriKind::Folder {
                return Err(invalid());
            }
            let range = locate(f)?;
            if matches!(at, RootlistPosition::Top) {
                Some(("addAfterItem", range.start))
            } else {
                Some(("addBeforeItem", range.end - 1))
            }
        }
        RootlistPosition::BeforeUri(u) => Some(("addBeforeItem", locate(u)?.start)),
        RootlistPosition::AfterUri(u) => Some(("addAfterItem", locate(u)?.end - 1)),
        _ => None,
    };
    if let Some((key, i)) = marker {
        anchor = Some(i);
        mov.insert(key.into(), json!({"uri":links[i],"attributes":{}}));
    } else {
        apply_rootlist_position(at, &mut mov);
    }
    let mut seen = std::collections::HashSet::new();
    let mut moving = Vec::new();
    for source in items {
        for i in locate(source)? {
            if Some(i) == anchor || !seen.insert(i) {
                return Err(invalid());
            }
            moving.push(json!({"uri":links[i],"attributes":{}}));
        }
    }
    mov.insert("items".into(), Value::Array(moving));
    let mut body = list_changes_payload(vec![json!({"kind":"MOV","mov":mov})]);
    body["baseRevision"] = json!(revision);
    Ok(body)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn root() -> Value {
        let links = [
            "spotify:start-group:a:One",
            "spotify:playlist:p",
            "spotify:start-group:b:Two",
            "spotify:end-group:b",
            "spotify:end-group:a",
            "spotify:playlist:q",
        ];
        json!({"revision":"r","contents":{"items":links.map(|uri|json!({"uri":uri}))}})
    }
    #[test]
    fn nested_moves_use_marker_ranges_and_reject_cycles() {
        let a = Uri::folder("lab", "a");
        let b = Uri::folder("lab", "b");
        let q = Uri::playlist("q");
        let top = RootlistPosition::Top;
        let moved = movement(&root(), std::slice::from_ref(&a), None, &RootlistPosition::BeforeUri(q.clone())).unwrap();
        let op = &moved["deltas"][0]["ops"][0]["mov"];
        assert_eq!(moved["baseRevision"], "r");
        assert_eq!(op["items"].as_array().unwrap().len(), 5);
        assert_eq!(op["addBeforeItem"]["uri"], q.as_str());
        assert!(movement(&root(), std::slice::from_ref(&a), Some(&b), &top).is_err());
        let inside = movement(&root(), std::slice::from_ref(&q), Some(&a), &top).unwrap();
        assert_eq!(inside["deltas"][0]["ops"][0]["mov"]["addAfterItem"]["uri"], "spotify:start-group:a:One");
        let after = movement(&root(), &[q], None, &RootlistPosition::AfterUri(a)).unwrap();
        assert_eq!(after["deltas"][0]["ops"][0]["mov"]["addAfterItem"]["uri"], "spotify:end-group:a");
    }
}
