//! Tags of files and folders. Every folder with something tagged in it has a `.tags.csv`: one row per
//! file, one column per tag, and a number from 0 to 1 in between. The row of a folder has a slash at
//! the end. Folders without tags in them have no such file.

mod filter;
mod host;
mod keeper;

pub use filter::{TagCondition, TagFilter, TagTest};
pub use host::HostTags;
pub use keeper::{edits_to_add, is_tags_file, no_callback, tagged, FileMove, TagKeeper, TagsCallback};

use crate::models::FileEntry;
use std::collections::BTreeMap;

pub const TAGS_FILE_NAME: &str = ".tags.csv";
pub const FAVORITE: &str = "favorite";
const FILE_COLUMN: &str = "file";
const MAX_TAG_CHARS: usize = 40;

/// What a file or a folder is called in the table. Some storages can have both with one name.
pub fn row_name(name: &str, is_dir: bool) -> String {
    if is_dir { format!("{name}/") } else { name.to_string() }
}

pub fn row_of(entry: &FileEntry) -> String {
    row_name(&entry.name, entry.is_dir)
}

/// What the `.tags.csv` of a folder says.
#[derive(Debug, Clone, PartialEq)]
pub struct TagTable {
    separator: char,
    tags: Vec<String>,
    /// The cells of every file as they are written, one for each tag. An empty one counts as 0.
    rows: BTreeMap<String, Vec<String>>,
}

impl Default for TagTable {
    fn default() -> Self {
        Self { separator: ',', tags: Vec::new(), rows: BTreeMap::new() }
    }
}

/// A change to the tags of one folder.
#[derive(Debug, Clone, PartialEq)]
pub enum TagEdit {
    Set { file: String, tag: String, on: bool },
    Rename { from: String, to: String },
    /// The file is gone.
    Forget { file: String },
    /// The tags that a file had in another folder. With `replace` they win over what is known here,
    /// otherwise they only fill what is empty, so that a tag that was removed doesn't come back.
    Add { file: String, cells: Vec<(String, String)>, replace: bool },
}

/// The name of a tag as it is written, or what is wrong with it.
pub fn clean_tag(name: &str) -> Result<String, &'static str> {
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    if name.is_empty() {
        Err("Type a name for the tag")
    } else if name.chars().count() > MAX_TAG_CHARS {
        Err("Use 40 characters at most")
    } else if name.chars().any(char::is_control) {
        Err("This name has characters that can't be used")
    } else if same_tag(&name, FILE_COLUMN) {
        Err("“file” is the name of the first column, so it can't be a tag")
    } else {
        Ok(name)
    }
}

pub fn same_tag(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

fn number(cell: &str) -> f64 {
    // Spreadsheets of many countries write 0,85.
    let value = cell.trim().replace(',', ".").parse::<f64>().unwrap_or(0.0);
    if value.is_finite() { value.clamp(0.0, 1.0) } else { 0.0 }
}

impl TagTable {
    /// Reads a file. An error means that the file is something else or damaged. It must not be
    /// written then, because what it says would be lost.
    pub fn parse(text: &str) -> Result<Self, String> {
        // What the engine puts in place of bytes that are no UTF-8.
        if text.contains('\u{fffd}') {
            return Err("it isn't saved as UTF-8 text".to_string());
        }
        let text = text.strip_prefix('\u{feff}').unwrap_or(text);
        if text.trim().is_empty() {
            return Ok(Self::default());
        }
        let header = text.lines().next().unwrap_or_default();
        let separator = [',', ';', '\t'].into_iter().max_by_key(|c| (header.matches(*c).count(), *c == ','));
        let separator = separator.unwrap_or(',');
        let mut records = read_records(text, separator)?.into_iter();
        let mut header = records.next().unwrap_or_default();
        if header.is_empty() || !same_tag(header[0].trim(), FILE_COLUMN) {
            return Err("its first column isn't called “file”".to_string());
        }
        // Spreadsheets like to add empty columns.
        while header.len() > 1 && header.last().is_some_and(|name| name.trim().is_empty()) {
            header.pop();
        }
        let tags: Vec<String> = header[1..].iter().map(|name| name.trim().to_string()).collect();
        for (i, tag) in tags.iter().enumerate() {
            if tag.is_empty() {
                return Err("a column has no name".to_string());
            }
            if tags[..i].iter().any(|other| same_tag(other, tag)) {
                return Err(format!("two columns are called “{tag}”"));
            }
        }
        let mut table = Self { separator, tags, rows: BTreeMap::new() };
        for mut record in records {
            let file = std::mem::take(&mut record[0]);
            let mut cells = record.split_off(1);
            if cells.iter().skip(table.tags.len()).any(|cell| !cell.trim().is_empty()) {
                return Err(format!("the row of “{file}” has more cells than there are columns"));
            }
            cells.resize(table.tags.len(), String::new());
            if file.is_empty() {
                if cells.iter().all(|cell| cell.trim().is_empty()) {
                    continue;
                }
                return Err("a row has no file name".to_string());
            }
            let row = table.rows.entry(file).or_insert_with(|| cells.clone());
            for (known, cell) in row.iter_mut().zip(cells) {
                if number(&cell) > number(known) {
                    *known = cell;
                }
            }
        }
        Ok(table)
    }

    pub fn to_csv(&self) -> String {
        // Excel takes a file without this mark for something else than UTF-8.
        let mut out = String::from('\u{feff}');
        let mut line = |first: &str, cells: &[String]| {
            for (i, cell) in std::iter::once(first).chain(cells.iter().map(String::as_str)).enumerate() {
                if i > 0 {
                    out.push(self.separator);
                }
                let plain = !cell.contains([self.separator, '"', '\n', '\r']) && cell.trim() == cell;
                if plain {
                    out.push_str(cell);
                } else {
                    out.push('"');
                    out.push_str(&cell.replace('"', "\"\""));
                    out.push('"');
                }
            }
            out.push('\n');
        };
        line(FILE_COLUMN, &self.tags);
        for (file, cells) in &self.rows {
            line(file, cells);
        }
        out
    }

    /// The tags in the order of the columns.
    pub fn tags(&self) -> &[String] {
        &self.tags
    }

    /// Whether no file has any tag, so that no file is needed.
    pub fn is_empty(&self) -> bool {
        self.rows.values().flatten().all(|cell| number(cell) <= 0.0)
    }

    fn column(&self, tag: &str) -> Option<usize> {
        self.tags.iter().position(|known| same_tag(known, tag))
    }

    /// From 0 to 1.
    pub fn value(&self, file: &str, tag: &str) -> f64 {
        let cell = self.column(tag).and_then(|i| self.rows.get(file)?.get(i));
        cell.map_or(0.0, |cell| number(cell))
    }

    pub fn has(&self, file: &str, tag: &str) -> bool {
        self.value(file, tag) > 0.0
    }

    /// Whether anybody has said yes, no or something in between.
    pub fn is_known(&self, file: &str, tag: &str) -> bool {
        let cell = self.column(tag).and_then(|i| self.rows.get(file)?.get(i));
        cell.is_some_and(|cell| !cell.trim().is_empty())
    }

    /// What a file is tagged with.
    pub fn tags_of(&self, file: &str) -> Vec<(&str, f64)> {
        let Some(row) = self.rows.get(file) else { return Vec::new() };
        let tags = self.tags.iter().zip(row).map(|(tag, cell)| (tag.as_str(), number(cell)));
        tags.filter(|(_, value)| *value > 0.0).collect()
    }

    /// The tags of a file, as [`TagEdit::Add`] takes them.
    pub fn cells(&self, file: &str) -> Vec<(String, String)> {
        let Some(row) = self.rows.get(file) else { return Vec::new() };
        let cells = self.tags.iter().cloned().zip(row.iter().cloned());
        cells.filter(|(_, cell)| number(cell) > 0.0).collect()
    }

    pub fn files(&self) -> impl Iterator<Item = &String> {
        self.rows.keys()
    }

    fn put(&mut self, file: &str, tag: &str, cell: String) {
        let i = self.column(tag).unwrap_or_else(|| {
            self.tags.push(tag.to_string());
            self.rows.values_mut().for_each(|row| row.push(String::new()));
            self.tags.len() - 1
        });
        let width = self.tags.len();
        self.rows.entry(file.to_string()).or_insert_with(|| vec![String::new(); width])[i] = cell;
    }

    pub fn apply(&mut self, edit: &TagEdit) {
        match edit {
            TagEdit::Set { file, tag, on: true } => self.put(file, tag, "1".to_string()),
            TagEdit::Set { file, tag, on: false } => {
                // What isn't there needs no 0.
                if self.column(tag).is_some() && self.rows.contains_key(file) {
                    self.put(file, tag, "0".to_string());
                }
            }
            TagEdit::Rename { from, to } => {
                if let Some(row) = self.rows.remove(from) {
                    self.rows.insert(to.clone(), row);
                }
            }
            TagEdit::Forget { file } => {
                self.rows.remove(file);
            }
            TagEdit::Add { file, cells, replace } => {
                for (tag, cell) in cells {
                    let known = self.column(tag).and_then(|i| self.rows.get(file)?.get(i));
                    if *replace || known.is_none_or(|known| known.trim().is_empty()) {
                        self.put(file, tag, cell.clone());
                    }
                }
            }
        }
    }
}

/// The cells of every line. Empty lines are left out.
fn read_records(text: &str, separator: char) -> Result<Vec<Vec<String>>, String> {
    let mut records = Vec::new();
    let mut record = Vec::new();
    let mut cell = String::new();
    let mut quoted = false;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if quoted {
            match c {
                '"' if chars.peek() == Some(&'"') => cell.extend(chars.next()),
                '"' => quoted = false,
                _ => cell.push(c),
            }
        } else if c == '"' && cell.is_empty() {
            quoted = true;
        } else if c == separator {
            record.push(std::mem::take(&mut cell));
        } else if c == '\n' || c == '\r' {
            if !record.is_empty() || !cell.is_empty() {
                record.push(std::mem::take(&mut cell));
                records.push(std::mem::take(&mut record));
            }
        } else {
            cell.push(c);
        }
    }
    if quoted {
        return Err("a quotation mark is never closed".to_string());
    }
    if !record.is_empty() || !cell.is_empty() {
        record.push(cell);
        records.push(record);
    }
    Ok(records)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(file: &str, tag: &str, on: bool) -> TagEdit {
        TagEdit::Set { file: file.into(), tag: tag.into(), on }
    }

    fn table(edits: &[TagEdit]) -> TagTable {
        let mut table = TagTable::default();
        edits.iter().for_each(|edit| table.apply(edit));
        table
    }

    #[test]
    fn a_table_is_read_as_it_was_written() {
        let names = ["夏日旅行 上海.jpg", "a, b.jpg", "say \"hi\".txt", " space.jpg", "two\nlines.txt", "=1+1.jpg", "é;ü.png"];
        let mut edits: Vec<TagEdit> = names.iter().map(|name| set(name, "favorite", true)).collect();
        edits.push(set(names[0], "海, 沙滩", true));
        edits.push(set(names[1], "favorite", false));
        let table = table(&edits);
        let csv = table.to_csv();
        assert!(csv.starts_with("\u{feff}file,favorite,\"海, 沙滩\"\n"), "{csv}");
        assert_eq!(TagTable::parse(&csv).unwrap(), table);
        assert!(table.has(names[0], "海, 沙滩") && !table.has(names[1], "favorite") && table.has(names[4], "Favorite"));
    }

    #[test]
    fn files_of_other_programs_are_understood() {
        // Excel in Germany, and numbers of a model.
        let excel = TagTable::parse("\u{feff}File;beach;blurry;\r\na.jpg;0,85;1;\r\n\r\nb.jpg;;\r\n").unwrap();
        assert_eq!((excel.value("a.jpg", "beach"), excel.value("a.jpg", "blurry")), (0.85, 1.0));
        assert_eq!(excel.tags_of("b.jpg"), []);
        assert!(excel.to_csv().contains("a.jpg;0,85;1\n"), "stays as it was: {}", excel.to_csv());
        let odd = TagTable::parse("file,x\na,2\nb,-1\nc,yes\nd,NaN\ne, 0.5 \n").unwrap();
        let values = ["a", "b", "c", "d", "e"].map(|file| odd.value(file, "x"));
        assert_eq!(values, [1.0, 0.0, 0.0, 0.0, 0.5]);
        assert!(TagTable::parse("").unwrap().is_empty());
    }

    #[test]
    fn what_can_not_be_read_is_refused() {
        for text in [
            "name,favorite\na.jpg,1\n",
            "file,favorite\n\"a.jpg,1\n",
            "file,favorite,Favorite\na.jpg,1,0\n",
            "file,,beach\na.jpg,1,0\n",
            "file,beach\na.jpg,1,1\n",
            "file,beach\n,1\n",
            "file,\u{fffd}\u{fffd}\na.jpg,1\n",
            "just some text",
        ] {
            assert!(TagTable::parse(text).is_err(), "{text}");
        }
    }

    #[test]
    fn edits_change_only_what_they_are_about() {
        let mut table = TagTable::parse("file,beach,score\na.jpg,0.4,0.123456789\nb.jpg,1,\n").unwrap();
        table.apply(&set("a.jpg", "Beach", false));
        table.apply(&set("c.jpg", "beach", false));
        table.apply(&set("b.jpg", "new", true));
        assert_eq!(table.to_csv(), "\u{feff}file,beach,score,new\na.jpg,0,0.123456789,\nb.jpg,1,,1\n");
        table.apply(&TagEdit::Rename { from: "b.jpg".into(), to: "z.jpg".into() });
        assert!(table.has("z.jpg", "new") && !table.has("b.jpg", "new"));

        // A tag that was removed here doesn't come back with an upload, but with a file that is moved here.
        let cells = vec![("beach".to_string(), "1".to_string()), ("score".to_string(), "0.9".to_string())];
        table.apply(&TagEdit::Add { file: "a.jpg".into(), cells: cells.clone(), replace: false });
        assert_eq!((table.value("a.jpg", "beach"), table.value("a.jpg", "score")), (0.0, 0.123456789));
        table.apply(&TagEdit::Add { file: "a.jpg".into(), cells, replace: true });
        assert_eq!((table.value("a.jpg", "beach"), table.value("a.jpg", "score")), (1.0, 0.9));

        assert!(!table.is_empty());
        table.apply(&TagEdit::Forget { file: "a.jpg".into() });
        table.apply(&set("z.jpg", "beach", false));
        table.apply(&set("z.jpg", "new", false));
        assert!(table.is_empty());
    }

    #[test]
    fn names_of_tags() {
        assert_eq!(clean_tag("  two   words ").unwrap(), "two words");
        for bad in ["", "  ", "File", &"x".repeat(41)] {
            assert!(clean_tag(bad).is_err(), "{bad}");
        }
    }
}
