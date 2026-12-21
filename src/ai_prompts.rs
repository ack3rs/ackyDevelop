//! Your own AI prompts (#29): each one an item in the editor's
//! right-click AI menu, saying what code it is sent and what happens to
//! the answer. Kept only in your global settings.

use serde::{Deserialize, Deserializer, Serialize};

/// What a prompt works on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum WorksOn {
    /// The function right-clicked in.
    #[default]
    Function,
    /// The selection.
    Selection,
    /// The whole file.
    File,
}

impl WorksOn {
    pub const ALL: [Self; 3] = [Self::Function, Self::Selection, Self::File];

    /// As the menu shows it, next to each prompt.
    pub fn short(self) -> &'static str {
        match self {
            Self::Function => "function",
            Self::Selection => "selection",
            Self::File => "whole file",
        }
    }

    /// As Settings shows it.
    pub fn label(self) -> &'static str {
        match self {
            Self::Function => "Function at the click",
            Self::Selection => "Selection",
            Self::File => "Whole file",
        }
    }
}

/// What happens to the answer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Reply {
    /// Shown in the AI panel.
    #[default]
    Panel,
    /// Put in place of the code it was sent.
    Replace,
    /// Put on the lines after the code it was sent.
    Insert,
    /// Put on the clipboard.
    Copy,
    /// AI Comments' own rule: only comment lines are added. Built-in only.
    Comments,
}

impl Reply {
    /// The choices Settings offers every prompt.
    pub const CHOICES: [Self; 4] = [Self::Panel, Self::Replace, Self::Insert, Self::Copy];

    pub fn label(self) -> &'static str {
        match self {
            Self::Panel => "Show it in the AI panel",
            Self::Replace => "Replace the code it was sent",
            Self::Insert => "Insert it below",
            Self::Copy => "Copy it to the clipboard",
            Self::Comments => "Add comments only",
        }
    }
}

/// A word from settings.toml; one we don't know is the default, so a
/// typo never stops the file loading.
fn lenient<'de, D, T>(d: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Default + for<'a> Deserialize<'a>,
{
    let value = toml::Value::deserialize(d)?;
    Ok(value.try_into().unwrap_or_default())
}

macro_rules! words {
    ($t:ty { $($word:literal => $v:ident),* }) => {
        impl<'de> Deserialize<'de> for $t {
            fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
                let word = String::deserialize(d)?;
                Ok(match word.as_str() {
                    $($word => Self::$v,)*
                    _ => Self::default(),
                })
            }
        }
    };
}
words!(WorksOn { "function" => Function, "selection" => Selection, "file" => File });
words!(Reply { "panel" => Panel, "replace" => Replace, "insert" => Insert, "copy" => Copy, "comments" => Comments });

/// One prompt: an item in Right-click › AI.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Prompt {
    pub title: String,
    /// Shown on hover in the menu.
    pub description: String,
    pub prompt: String,
    #[serde(deserialize_with = "lenient")]
    pub works_on: WorksOn,
    /// Lines sent from before it, when ticked.
    pub before: Option<u32>,
    /// Lines sent from after it, when ticked.
    pub after: Option<u32>,
    /// The file's package and imports.
    pub imports: bool,
    /// The whole file, in place of the lines before and after.
    pub whole_file: bool,
    #[serde(deserialize_with = "lenient")]
    pub answer: Reply,
    /// AI Comments, which Reset puts back.
    pub builtin: bool,
}

impl Default for Prompt {
    fn default() -> Self {
        Self {
            title: "New Prompt".into(),
            description: String::new(),
            prompt: String::new(),
            works_on: WorksOn::Function,
            before: None,
            after: None,
            imports: false,
            whole_file: false,
            answer: Reply::Panel,
            builtin: false,
        }
    }
}

impl Prompt {
    /// What is really done with the answer: only the built-in prompt may
    /// keep to comments.
    pub fn reply(&self) -> Reply {
        match self.answer {
            Reply::Comments if !self.builtin => Reply::Panel,
            r => r,
        }
    }
}

/// The built-in prompt.
pub fn ai_comments() -> Prompt {
    Prompt {
        title: "AI Comments".into(),
        description: "Comments the function, changing no code".into(),
        prompt: crate::editor::ai_comments::SYSTEM_PROMPT.into(),
        answer: Reply::Comments,
        builtin: true,
        ..Prompt::default()
    }
}

/// The prompts a new settings file starts with.
pub fn starters() -> Vec<Prompt> {
    vec![ai_comments()]
}

/// `[ai]` in settings.toml.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Ai {
    pub prompts: Vec<Prompt>,
}

impl Default for Ai {
    fn default() -> Self {
        Self { prompts: starters() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::Settings;

    fn explain() -> Prompt {
        Prompt {
            title: "Explain".into(),
            description: "Says what it does".into(),
            prompt: "Explain this code.".into(),
            works_on: WorksOn::Selection,
            before: Some(20),
            after: None,
            imports: true,
            whole_file: false,
            answer: Reply::Panel,
            builtin: false,
        }
    }

    #[test]
    fn fresh_settings_have_ai_comments() {
        assert_eq!(Settings::default().ai.prompts, vec![ai_comments()]);
        assert_eq!(ai_comments().answer, Reply::Comments);
        assert!(ai_comments().builtin);
    }

    #[test]
    fn prompts_round_trip_through_toml() {
        let mut s = Settings::default();
        s.ai.prompts.push(explain());
        let text = toml::to_string(&s).unwrap();
        assert!(text.contains("[[ai.prompts]]"), "{text}");
        assert!(text.contains("works_on = \"selection\""), "{text}");
        let back = Settings::from_toml(&text).unwrap();
        assert_eq!(back.ai.prompts, s.ai.prompts);
    }

    #[test]
    fn unknown_values_in_a_prompt_fall_back() {
        let text = "[editor]\nline_height = 1.7\n\n[[ai.prompts]]\ntitle = \"X\"\nworks_on = \"nope\"\nanswer = \"bogus\"\n";
        let s = Settings::from_toml(text).unwrap();
        assert_eq!(s.editor.line_height, 1.7);
        assert_eq!(s.ai.prompts.len(), 1);
        let p = &s.ai.prompts[0];
        assert_eq!(p.title, "X");
        assert_eq!(p.works_on, WorksOn::Function);
        assert_eq!(p.answer, Reply::Panel);
    }
}
