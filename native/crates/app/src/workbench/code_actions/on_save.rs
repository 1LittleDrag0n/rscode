//! saveParticipants.ts `CodeActionOnSaveParticipant`: on an explicit save `editor.codeActionsOnSave` applies the
//! source actions of its kinds over the whole file, after trimming whitespace and before formatting.

use std::collections::BTreeMap;
use std::path::Path;
use std::rc::Weak;

use gpui::{AnyWindowHandle, AsyncApp, Context, Task, WeakEntity};
use serde_json::{Value, json};

use super::*;
use crate::editor::on_disk;
use crate::workbench::auto_save::SaveReason;
use crate::workbench::editor_options::CODE_ACTIONS_TRIGGER_ON_FOCUS_CHANGE;
use crate::workbench::format::text_in_range;
use crate::workbench::text_files::{DraftSave, FileOperation};
use crate::workbench::host_requests::{range, uri_parts};
use crate::workbench::text_input::SavePhase;

const SOURCE_FIX_ALL: &str = "source.fixAll";

impl Workbench {
    /// `participate`: `None` when the setting asks for nothing on this save.
    pub(in crate::workbench) fn code_actions_on_save(&mut self, (scheme, path): (&str, &Path), reason: SaveReason, draft: Option<Weak<DraftSave>>, cx: &mut Context<Self>) -> Option<Task<bool>> {
        // A save on window change runs while no window is active; the port has one window per process.
        let window = cx.active_window().or_else(|| cx.windows().first().copied())?;
        let editor = self.editors.model(scheme, path)?;
        let (kinds, excludes) = on_save_kinds(&self.language_setting(editor, "editor.codeActionsOnSave"), reason);
        if kinds.is_empty() {
            return None;
        }
        self.run_save_participants(scheme, path, reason, SavePhase::BeforeFormat, cx);
        Some(self.apply_on_save_actions((scheme, path), kinds, excludes, (draft, None), window, cx))
    }

    /// `triggerCodeActionsCommand` on window focus and active editor changes: with
    /// `editor.codeActions.triggerOnFocusChange` and `files.autoSave` `afterDelay`, the active editor's `always`
    /// source kinds run, leaving out the `never` and `false` ones (1.150.0, #350988).
    pub(in crate::workbench) fn trigger_code_actions_on_focus_change(&mut self, cx: &mut Context<Self>) {
        if !self.global_editor_option(&CODE_ACTIONS_TRIGGER_ON_FOCUS_CHANGE) || self.setting("files.autoSave") != "afterDelay" {
            return;
        }
        let Some(window) = cx.active_window().or_else(|| cx.windows().first().copied()) else { return };
        let Some(editor) = self.editors.active() else { return };
        let Value::Object(setting) = self.language_setting(editor, "editor.codeActionsOnSave") else { return };
        let kinds: Vec<_> = setting.iter().filter(|(kind, value)| *value == "always" && contains("source", kind)).map(|(kind, _)| kind.clone()).collect();
        if kinds.is_empty() { return; }
        let excludes = excluded_actions(&setting);
        let (scheme, path) = (editor.document().scheme.clone(), editor.document().path.clone());
        let operation = on_disk(&scheme).then(|| self.text_files.observe_file_save(&path));
        self.apply_on_save_actions((&scheme, &path), kinds, excludes, (None, operation), window, cx).detach();
    }

    /// `applyOnSaveActions`: each kind's actions over the whole file, one kind after the other.
    fn apply_on_save_actions(&mut self, (scheme, path): (&str, &Path), kinds: Vec<String>, excludes: Vec<String>, (draft, operation): (Option<Weak<DraftSave>>, Option<Rc<FileOperation>>), window: AnyWindowHandle, cx: &mut Context<Self>) -> Task<bool> {
        let (scheme, path) = (scheme.to_owned(), path.to_owned());
        cx.spawn(async move |workbench, cx| {
            let _operation = operation;
            let mut filter = Filter { excludes, include_source_actions: true, ..Filter::default() };
            for kind in kinds {
                filter.include = Some(kind);
                let trigger = Trigger { kind: AUTO, source: Source::Default, filter: filter.clone(), auto_apply: None, not_available: None, window: Some(window) };
                let calls = workbench.update(cx, |workbench, _| {
                    let editor = match &draft {
                        Some(attempt) => attempt.upgrade()?.draft_editor(workbench),
                        None => workbench.editors.model(&scheme, &path),
                    }?;
                    let scope = draft.as_ref().map(|attempt| (attempt.clone(), editor.text_model().version_id));
                    Some((workbench.code_action_calls(editor, full_range(&editor.document().lines), &trigger), scope))
                });
                let Ok(Some((calls, scope))) = calls else { return draft.is_none() };
                let set = Rc::new(collect_code_actions(calls, &filter, None).await);
                let safe = if let Some(scope) = scope {
                    apply_draft_actions(&workbench, cx, &set.valid, scope).await
                } else {
                    for item in set.valid.iter().cloned() {
                        let Ok(apply) = workbench.update(cx, |workbench, cx| workbench.apply_code_action(item, set.clone(), false, false, window, cx)) else { return false };
                        apply.await;
                    }
                    true
                };
                let _ = workbench.update(cx, |workbench, _| workbench.release_code_action_set(set));
                if !safe { return false; }
            }
            true
        })
    }
}

type DraftActionScope = (Weak<DraftSave>, u32);

fn draft_at<'a>(workbench: &'a Workbench, (attempt, version): &DraftActionScope) -> Option<&'a OpenEditor> {
    attempt.upgrade()?.draft_editor(workbench).filter(|editor| editor.text_model().version_id == *version)
}

enum DraftStep { Collect, Finish, Applied }

/// Resolve an ordered prefix without changing the draft. Apply compatible edits together at their original revision.
async fn apply_draft_actions(workbench: &WeakEntity<Workbench>, cx: &mut AsyncApp, items: &[CodeActionItem], scope: DraftActionScope) -> bool {
    let (mut batch, mut ranges, mut label) = (Vec::new(), BTreeMap::new(), None);
    for item in items.iter().cloned() {
        let Ok(Some(resolve)) = workbench.update(cx, |w, _| draft_at(w, &scope).map(|_| w.resolve_code_action(item))) else { return false };
        let mut action = resolve.await;
        let step = workbench.update(cx, |w, cx| {
            let editor = draft_at(w, &scope)?;
            let edits = if action["edit"].is_null() { Some(Vec::new()) } else { action["edit"].get_mut("edits").and_then(Value::as_array_mut).map(std::mem::take) };
            let local = edits.as_ref().is_some_and(|edits| edits.iter().all(|edit| {
                let range = &edit["textEdit"]["range"];
                edit["textEdit"].is_object() && edit["metadata"]["needsConfirmation"] != true
                    && edit["versionId"].as_u64().is_none_or(|version| version == u64::from(scope.1))
                    && (range.is_null() || ["startLineNumber", "startColumn", "endLineNumber", "endColumn"].iter().all(|field| range[*field].is_number()))
                    && uri_parts(&edit["resource"]).is_ok_and(|(scheme, path)| editor.document().is(scheme, &path))
            }));
            if !local || !action["command"].is_null() || !action["id"].is_null() {
                if !batch.is_empty() { return Some(DraftStep::Finish); }
                w.notify_error("A source action could not run on this draft. Use Save without Formatting before closing it.");
                return None;
            }
            let mut edits = edits.expect("validated above");
            let title = action["title"].as_str();
            // Leave the original native edit intact for snippets, EOL or fragments that can form CRLF when joined.
            let plain = edits.iter().all(|edit| {
                let text = &edit["textEdit"];
                text["range"].is_object() && text["eol"].is_null() && text["insertAsSnippet"] != true
                    && edit["metadata"].is_null() && text["text"].as_str().is_none_or(|text| !text.contains('\r'))
            });
            if plain {
                edits.retain(|edit| {
                    let text = &edit["textEdit"];
                    let (start, end) = range(editor, &text["range"]);
                    let replacement = text["text"].as_str().unwrap_or_default();
                    if start == end { !replacement.is_empty() } else { text_in_range(&editor.document().lines, start, end) != replacement }
                });
                if edits.is_empty() { return Some(DraftStep::Collect); }
                if add_draft_ranges(editor, &edits, &mut ranges) {
                    if batch.is_empty() { label = title.map(str::to_owned); }
                    batch.extend(edits);
                    return Some(DraftStep::Collect);
                }
            }
            if !batch.is_empty() { return Some(DraftStep::Finish); }
            apply_draft_edits(w, edits, title, cx).then(|| {
                if draft_at(w, &scope).is_some() { DraftStep::Collect } else { DraftStep::Applied }
            })
        });
        match step {
            Ok(Some(DraftStep::Collect)) => {}
            Ok(Some(DraftStep::Finish)) => break,
            Ok(Some(DraftStep::Applied)) => return true,
            _ => return false,
        }
    }
    workbench.update(cx, |w, cx| {
        draft_at(w, &scope).is_some() && (batch.is_empty() || apply_draft_edits(w, batch, label.as_deref(), cx))
    }).unwrap_or(false)
}

fn apply_draft_edits(workbench: &mut Workbench, edits: Vec<Value>, title: Option<&str>, cx: &mut Context<Workbench>) -> bool {
    workbench.apply_workspace_text_edits(&Value::Array(edits), &Value::Null, files::operations::new_undo_group(), title, cx).is_ok()
}

/// Same-anchor insertions and insertions touching a replacement are ambiguous; adjacent replacements are safe.
fn add_draft_ranges(editor: &OpenEditor, edits: &[Value], known: &mut BTreeMap<Position, Position>) -> bool {
    let mut spans: Vec<_> = edits.iter().map(|edit| range(editor, &edit["textEdit"]["range"])).collect();
    spans.sort_unstable();
    let overlaps = |(start, end): (Position, Position), (next, last): (Position, Position)| {
        start < last && next < end || (start == end || next == last) && (end == next || last == start)
    };
    if spans.windows(2).any(|pair| overlaps(pair[0], pair[1])) || spans.iter().any(|&(start, end)| {
        known.range(..=start).next_back().into_iter().chain(known.range(start..).next()).any(|(&other, &last)| overlaps((start, end), (other, last)))
    }) { return false; }
    known.extend(spans);
    true
}

/// The kinds to run in order and the kinds to leave out: an array setting runs on explicit saves only; an object
/// runs its kinds that are not `never`, `explicit` (or `true`) ones only on explicit saves, fix-all kinds first, a
/// kind inside another listed one dropped.
fn on_save_kinds(setting: &Value, reason: SaveReason) -> (Vec<String>, Vec<String>) {
    if reason == SaveReason::Auto {
        return (Vec::new(), Vec::new());
    }
    let explicit = reason == SaveReason::Explicit;
    let (items, excludes): (Vec<&str>, Vec<String>) = match setting {
        Value::Array(items) if explicit => (items.iter().filter_map(Value::as_str).collect(), Vec::new()),
        Value::Object(map) => {
            let on = |value: &Value| value.as_bool() != Some(false) && !value.is_null() && value != "" && value != "never";
            let items = map.iter().filter(|(_, value)| on(value)).map(|(kind, _)| kind.as_str()).collect();
            (items, excluded_actions(map))
        }
        _ => return (Vec::new(), Vec::new()),
    };
    let mut kinds: Vec<&str> = items.iter().copied().filter(|kind| items.iter().all(|other| other == kind || !contains(other, kind))).collect();
    if let Value::Object(map) = setting {
        kinds.sort_by_key(|kind| !contains(SOURCE_FIX_ALL, kind));
        kinds.retain(|kind| map[*kind] == "always" || (explicit && (map[*kind] == "explicit" || map[*kind] == true)));
    }
    (kinds.into_iter().map(str::to_owned).collect(), excludes)
}

/// `getExcludedActions`: the kinds set to `never` or `false`.
fn excluded_actions(setting: &serde_json::Map<String, Value>) -> Vec<String> {
    setting.iter().filter(|(_, value)| *value == "never" || **value == false).map(|(kind, _)| kind.clone()).collect()
}

fn full_range(lines: &[String]) -> Value {
    let last = lines.len().max(1);
    let end_column = lines.last().map_or(0, |line| line.encode_utf16().count()) + 1;
    json!({ "startLineNumber": 1, "startColumn": 1, "endLineNumber": last, "endColumn": end_column })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explicit_saves_run_the_kinds_fix_all_first_without_subsets() {
        let setting = json!({ "source.organizeImports": "explicit", "source.fixAll": true, "source.fixAll.eslint": "explicit", "source.addMissingImports": "never", "source.sortImports": "always" });
        let (kinds, excludes) = on_save_kinds(&setting, SaveReason::Explicit);
        assert_eq!(kinds, ["source.fixAll", "source.organizeImports", "source.sortImports"]);
        assert_eq!(excludes, ["source.addMissingImports"]);
        // saveParticipant.test.ts (1.150.0, #350988): `false` excludes too.
        let (kinds, excludes) = on_save_kinds(&json!({ "source.fixAll": "explicit", "source.fixAll.eslint": false }), SaveReason::Explicit);
        assert_eq!((kinds, excludes), (vec!["source.fixAll".to_owned()], vec!["source.fixAll.eslint".to_owned()]));
        assert_eq!(on_save_kinds(&setting, SaveReason::FocusChange).0, ["source.sortImports"], "only always on other saves");
        assert!(on_save_kinds(&setting, SaveReason::Auto).0.is_empty());
        assert_eq!(on_save_kinds(&json!(["source.fixAll"]), SaveReason::Explicit).0, ["source.fixAll"]);
        assert!(on_save_kinds(&json!(["source.fixAll"]), SaveReason::WindowChange).0.is_empty());
    }
}
