use super::{row_of, TagTable};
use crate::models::FileEntry;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TagTest {
    Has,
    HasNot,
    Above(f64),
    Below(f64),
}

#[derive(Debug, Clone, PartialEq)]
pub struct TagCondition {
    pub tag: String,
    pub test: TagTest,
}

/// Which files and folders are shown.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct TagFilter {
    pub conditions: Vec<TagCondition>,
    /// One condition is enough.
    pub any: bool,
    /// Leaves out files that nobody has given a value. They count as 0 otherwise.
    pub only_known: bool,
}

impl TagFilter {
    pub fn has(tag: &str) -> Self {
        let condition = TagCondition { tag: tag.to_string(), test: TagTest::Has };
        Self { conditions: vec![condition], ..Default::default() }
    }

    /// Files with all of these tags, or with any of them.
    pub fn has_tags(tags: &[String], any: bool) -> Self {
        let conditions = tags.iter().map(|tag| TagCondition { tag: tag.clone(), test: TagTest::Has }).collect();
        Self { conditions, any: any && tags.len() > 1, only_known: false }
    }

    /// The tags, when having them is all the filter asks for.
    pub fn plain_tags(&self) -> Option<Vec<String>> {
        let tag = |c: &TagCondition| (c.test == TagTest::Has).then(|| c.tag.clone());
        self.conditions.iter().map(tag).collect()
    }

    /// `table` is the one of the folder the file is in.
    pub fn matches(&self, table: Option<&TagTable>, file: &str) -> bool {
        let meets = |condition: &TagCondition| {
            let value = table.map_or(0.0, |table| table.value(file, &condition.tag));
            let is_known = || table.is_some_and(|table| table.is_known(file, &condition.tag));
            let fits = match condition.test {
                TagTest::Has => value > 0.0,
                TagTest::HasNot => value <= 0.0,
                TagTest::Above(limit) => value > limit,
                TagTest::Below(limit) => value < limit,
            };
            fits && (!self.only_known || is_known())
        };
        if self.any {
            self.conditions.iter().any(meets)
        } else {
            self.conditions.iter().all(meets)
        }
    }

    /// Folders without any tag are never shown: most have none, and “not blurry” is about pictures.
    pub fn shows(&self, table: Option<&TagTable>, entry: &FileEntry) -> bool {
        let row = row_of(entry);
        self.matches(table, &row) && (!entry.is_dir || table.is_some_and(|table| !table.tags_of(&row).is_empty()))
    }

    /// For example "beach above 0.8 and not blurry".
    pub fn label(&self) -> String {
        let parts = self.conditions.iter().map(|TagCondition { tag, test }| match test {
            TagTest::Has => tag.clone(),
            TagTest::HasNot => format!("not {tag}"),
            TagTest::Above(limit) => format!("{tag} above {limit}"),
            TagTest::Below(limit) => format!("{tag} below {limit}"),
        });
        parts.collect::<Vec<_>>().join(if self.any { " or " } else { " and " })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conditions_can_be_combined() {
        let table = TagTable::parse("file,beach,blurry\na.jpg,0.9,0.1\nb.jpg,0.9,1\nc.jpg,0.2,\nd.jpg,0,0\n").unwrap();
        let condition = |tag: &str, test| TagCondition { tag: tag.into(), test };
        let found = |filter: &TagFilter| {
            let files = ["a.jpg", "b.jpg", "c.jpg", "d.jpg", "new.jpg"];
            files.into_iter().filter(|file| filter.matches(Some(&table), file)).map(|f| &f[..1]).collect::<String>()
        };
        assert_eq!(found(&TagFilter::has("Beach")), "abc");
        let mut filter = TagFilter {
            conditions: vec![condition("beach", TagTest::Above(0.8)), condition("blurry", TagTest::Below(0.3))],
            ..Default::default()
        };
        assert_eq!((found(&filter).as_str(), filter.label().as_str()), ("a", "beach above 0.8 and blurry below 0.3"));
        filter.any = true;
        assert_eq!(found(&filter), "abcdn");
        filter.only_known = true;
        assert_eq!(found(&filter), "abd");
        let not = TagFilter { conditions: vec![condition("beach", TagTest::HasNot)], ..Default::default() };
        assert_eq!((found(&not).as_str(), not.plain_tags()), ("dn", None));
        assert!(not.matches(None, "x") && !TagFilter::has("beach").matches(None, "x"));
        let both = ["beach".to_string(), "blurry".to_string()];
        let all = TagFilter::has_tags(&both, false);
        assert_eq!((found(&all).as_str(), all.label().as_str(), all.plain_tags()), ("ab", "beach and blurry", Some(both.to_vec())));
        let any = TagFilter::has_tags(&both, true);
        assert_eq!((found(&any).as_str(), any.label().as_str()), ("abc", "beach or blurry"));
        assert_eq!(TagFilter::has_tags(&both[..1], true), TagFilter::has("beach"));
    }
}
