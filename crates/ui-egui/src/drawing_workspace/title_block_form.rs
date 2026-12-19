//! The Title Block window (SolidCraft Android port): every text cell of the sheet's title block in
//! one form, each with the text it shows now. Apply types the changed ones over the design's values in
//! one `drawing.sheet.set`, so a whole title block filled in is one undo step; a field cleared goes
//! back to what the design gives. Sheet Settings' Title block section opens it; commands never do.

use serde_json::{Map, Value, json};
use solidcraft_engine::doc::drawing::Sheet;
use solidcraft_engine::doc::ids;

use crate::SolveApp;
use crate::drawing_sheet_page::active_sheet;
use crate::ui_kit;

const INSPECT: &str = "drawing.inspect";

/// One text cell of the block.
struct Field {
    /// The cell's name, as `title_block_overrides` takes it.
    cell: String,
    /// The cell's label on the sheet, or its name for a cell without one.
    label: String,
    /// What the design gives the cell, shown while the field is empty.
    given: String,
    /// The text typed over it when the window opened, or the given one.
    was: String,
    text: String,
}

/// The window while it is open.
pub(super) struct Form {
    /// The design tab, the drawing and the sheet it was opened on: it closes when one is no longer open.
    owner: (u64, u64, u64),
    fields: Vec<Field>,
}

/// The cells of `sheet` as `cells` (`drawing.inspect`'s `title_block_cells`) lists them.
fn fields(sheet: &Sheet, cells: &[Value]) -> Vec<Field> {
    let block = sheet.title_block.as_ref();
    let label = |name: &str| {
        let cell = block.and_then(|block| block.cells.iter().find(|cell| cell.name == name));
        let label = cell.and_then(|cell| cell.label.as_ref()).map(|label| label.text.trim().to_owned());
        label.filter(|label| !label.is_empty()).unwrap_or_else(|| name.replace('_', " "))
    };
    let field = |cell: &Value| {
        let name = cell["name"].as_str()?;
        let shown = cell["text"].as_str().unwrap_or_default();
        // A text typed over the cell lists what it hides beside it.
        let given = cell["value"].as_str().unwrap_or(shown);
        Some(Field { cell: name.into(), label: label(name), given: given.into(), was: shown.into(), text: shown.into() })
    };
    cells.iter().filter_map(field).collect()
}

/// The `title_block_overrides` that take the form's changes: the typed text of each changed cell, or
/// null for one that is empty or back to what the design gives. Empty when nothing changed.
fn overrides(fields: &[Field]) -> Map<String, Value> {
    let changed = fields.iter().filter(|field| field.text != field.was);
    let typed = |field: &Field| !field.text.trim().is_empty() && field.text != field.given;
    changed.map(|field| (field.cell.clone(), if typed(field) { json!(field.text) } else { Value::Null })).collect()
}

/// The window for the sheet shown now; none without a drawing or a title block.
pub(super) fn open(app: &mut SolveApp) {
    let Some(id) = active_sheet(app) else { return };
    let inspected = match app.session.execute(INSPECT, &json!({})) {
        Ok(inspected) => inspected,
        Err(error) => return app.set_status(error.to_string(), true),
    };
    let Ok(drawing) = app.session.drawing(INSPECT) else { return };
    let Some((at, sheet)) = drawing.sheets.iter().enumerate().find(|(_, sheet)| sheet.id == id) else { return };
    let cells = inspected["sheets"][at]["title_block_cells"].as_array().map(Vec::as_slice).unwrap_or_default();
    let fields = fields(sheet, cells);
    let owner = (app.session.uid, drawing.id, id);
    app.drawing_workspace.title_block_form = (!fields.is_empty()).then_some(Form { owner, fields });
}

/// Draws the window when it is open, and runs Apply. Called once per frame.
pub(super) fn show(app: &mut SolveApp, ctx: &egui::Context) {
    let Some(mut form) = app.drawing_workspace.title_block_form.take() else { return };
    let (uid, drawing, sheet) = form.owner;
    let open = app.session.uid == uid
        && app.session.drawing(INSPECT).is_ok_and(|open| open.id == drawing && open.sheets.iter().any(|s| s.id == sheet && s.title_block.is_some()));
    if !super::active(app) || !open {
        return;
    }
    let (closed, action) = ui_kit::Window::new(egui::Id::unique("sc_title_block_form"), "settings", tr!("ui.title_block_form.title"))
        .cards(2.0)
        .fields()
        .keep_open_on_escape()
        .actions(tr!("ui.apply"), tr!("ui.cancel"), None)
        .show(ctx, true, |ui| {
            ui_kit::text(ui, tr!("ui.title_block_form.help"), ui_kit::Text::Note("ui.title_block_form.help"));
            for field in &mut form.fields {
                let (_, response) = ui_kit::row(ui, &field.label, |ui| ui_kit::text_field_reserving(ui, &mut field.text, &field.given, 0.0));
                crate::scenario::publish_target(&format!("drawing:title_block_form:{}", field.cell), response.rect);
            }
        });
    if closed || action == ui_kit::Action::Cancel {
        return;
    }
    if action == ui_kit::Action::Ok && apply(app, &form) {
        return;
    }
    app.drawing_workspace.title_block_form = Some(form);
}

/// Types the form's changes over the cells: one undo step, or none when nothing changed. False when
/// they are refused (a text too long): the status says why and the window stays with what was typed.
fn apply(app: &mut SolveApp, form: &Form) -> bool {
    let changes = overrides(&form.fields);
    if changes.is_empty() {
        return true;
    }
    match app.run("drawing.sheet.set", json!({"sheet": ids::encode(form.owner.2), "title_block_overrides": changes})) {
        Ok(_) => true,
        Err(error) => {
            app.set_status(error, true);
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scenario::Harness;

    /// The form lists every text cell by its label with the text it shows. OK types only the changed
    /// ones over the design's values, in one undo step; cleared, a cell shows the design's again.
    #[test]
    fn title_block_form_fills_the_cells_in_one_undo_step() {
        let mut h = Harness::new();
        h.app.preferences.workspace_follows_view = false;
        h.app.home.open = false;
        h.app.run("solid.box", json!({"length":40,"width":20,"height":3})).unwrap();
        crate::workspace::enter(&mut h.app, "drawing").unwrap();
        h.app.run("drawing.create", json!({"template": "tcvn-a3-part"})).unwrap();
        h.frames(2);
        open(&mut h.app);
        let mut form = h.app.drawing_workspace.title_block_form.take().unwrap();
        let find = |form: &Form, cell: &str| form.fields.iter().position(|field| field.cell == cell).unwrap();
        let (by, title) = (find(&form, "created_by"), find(&form, "title"));
        assert_eq!((form.fields[by].label.as_str(), form.fields[title].label.as_str()), ("Người vẽ", "Tên gọi"));
        let typed = |h: &Harness| h.app.session.drawing(INSPECT).unwrap().sheets[0].title_block_overrides.clone();
        // The template types its own note and document type: the form leaves them as they are.
        let mut expected = typed(&h);
        let undo = h.app.session.undo.len();
        assert!(apply(&mut h.app, &form));
        assert_eq!(h.app.session.undo.len(), undo, "nothing changed: no undo step");
        form.fields[by].text = "Trần Văn A".into();
        form.fields[title].text = "Giá đỡ".into();
        assert!(apply(&mut h.app, &form));
        assert_eq!(h.app.session.undo.len(), undo + 1, "one undo step");
        expected.insert("created_by".into(), "Trần Văn A".into());
        expected.insert("title".into(), "Giá đỡ".into());
        assert_eq!(typed(&h), expected);

        open(&mut h.app);
        h.frames(2);
        assert!(h.app.drawing_workspace.title_block_form.is_some(), "the window stays open");
        assert!(crate::scenario::rect_of("drawing:title_block_form:created_by").is_some());
        let mut form = h.app.drawing_workspace.title_block_form.take().unwrap();
        assert_eq!(form.fields[by].text, "Trần Văn A");
        form.fields[by].text.clear();
        assert_eq!(overrides(&form.fields), json!({"created_by": null}).as_object().cloned().unwrap());
        assert!(apply(&mut h.app, &form));
        expected.remove("created_by");
        assert_eq!(typed(&h), expected);
    }
}
