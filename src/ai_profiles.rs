//! AI Profiles: each one a model and how to reach it, set up once and
//! chosen by name by Code Suggestions, AI Prompts and each prompt. Shared
//! by all projects; kept only in your global settings.toml.

use serde::{Deserialize, Serialize};

use crate::settings::{Local, ProviderKind, Remote, Settings, Suggestions};

/// Where the fix for a prompt with no usable profile is.
const CHOOSE: &str = "Choose a profile in Settings › AI Prompts";

/// One `[[ai_profiles]]`: a model and how to reach it.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Profile {
    /// Stable: Code Suggestions and prompts name it, so a rename keeps them.
    pub id: String,
    pub name: String,
    pub kind: ProviderKind,
    /// OpenAI-compatible, FIM, Anthropic and Google: empty for the
    /// provider's own address.
    pub endpoint: String,
    pub api_key: String,
    pub model: String,
    /// FIM only: the prompt template's name; empty picks it from the model.
    pub template: String,
    /// On this Mac's model.
    pub local: Local,
    /// You allowed code to go to this profile's cloud provider.
    pub cloud_ok: bool,
}

impl Default for Profile {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            kind: ProviderKind::Local,
            endpoint: String::new(),
            api_key: String::new(),
            model: String::new(),
            template: String::new(),
            local: Local::default(),
            cloud_ok: false,
        }
    }
}

impl std::fmt::Debug for Profile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Profile")
            .field("id", &self.id)
            .field("name", &self.name)
            .field("kind", &self.kind)
            .field("model", &self.model)
            .finish_non_exhaustive()
    }
}

impl Profile {
    fn remote(&self) -> Remote {
        Remote {
            endpoint: self.endpoint.clone(),
            api_key: self.api_key.clone(),
            model: self.model.clone(),
            template: self.template.clone(),
        }
    }

    /// `base` (its timing and limits) asking this profile: the kind's slot
    /// filled from the profile, so every provider works as before.
    pub fn config(&self, base: &Suggestions) -> Suggestions {
        let mut s = base.clone();
        s.provider = Some(self.kind);
        s.cloud_ok = self.cloud_ok;
        match self.kind {
            ProviderKind::Chat => {
                s.endpoint = self.endpoint.clone();
                s.api_key = self.api_key.clone();
                s.model = self.model.clone();
            }
            ProviderKind::Fim => s.fim = self.remote(),
            ProviderKind::Anthropic => s.anthropic = self.remote(),
            ProviderKind::Google => s.google = self.remote(),
            ProviderKind::Local => s.local = self.local.clone(),
            ProviderKind::Apple => {}
        }
        s
    }

    /// Can answer AI Prompts: a provider that chats, or On this Mac with a
    /// model that follows prompts (or your own GGUF file).
    pub fn can_chat(&self) -> bool {
        match self.kind {
            ProviderKind::Local => local_can_chat(&self.local),
            kind => kind.can_chat(),
        }
    }
}

/// On this Mac's model follows prompts: an instruct model from the
/// catalog, or a file of your own (which may be either).
pub fn local_can_chat(local: &Local) -> bool {
    local.model == "custom"
        || crate::suggestions::catalog::find(&local.model).is_some_and(|p| p.follows_prompts)
}

/// An id for a new profile called `name`: "Qwen Fast" → "qwen-fast",
/// "-2", "-3"… when taken.
pub fn unique_id(name: &str, taken: &[Profile]) -> String {
    let mut base = String::new();
    for ch in name.trim().chars().flat_map(char::to_lowercase) {
        if ch.is_ascii_alphanumeric() {
            base.push(ch);
        } else if !base.is_empty() && !base.ends_with('-') {
            base.push('-');
        }
    }
    let base = base.trim_end_matches('-');
    let base = if base.is_empty() { "profile" } else { base };
    let free = |id: &str| !taken.iter().any(|p| p.id == id);
    if free(base) {
        return base.to_owned();
    }
    (2..)
        .map(|n| format!("{base}-{n}"))
        .find(|id| free(id))
        .unwrap_or_default()
}

impl Settings {
    pub fn profile(&self, id: &str) -> Option<&Profile> {
        if id.is_empty() {
            return None;
        }
        self.ai_profiles.iter().find(|p| p.id == id)
    }

    /// What suggestions ask: the chosen profile, or no provider when none
    /// is chosen or it's gone.
    pub fn suggestions_config(&self) -> Suggestions {
        match self.profile(&self.suggestions.profile) {
            Some(p) => p.config(&self.suggestions),
            None => Suggestions {
                provider: None,
                endpoint: String::new(),
                ..self.suggestions.clone()
            },
        }
    }

    /// The profile `p` runs on (its own, else AI Prompts' default), ready to
    /// ask, with its name; else what to fix, said as the fix.
    pub fn prompt_config(
        &self,
        p: &crate::ai_prompts::Prompt,
    ) -> Result<(Suggestions, String), String> {
        let id = if p.profile.is_empty() {
            &self.ai.profile
        } else {
            &p.profile
        };
        let profile = self.profile(id).ok_or(CHOOSE)?;
        let name = profile.name.clone();
        if !profile.can_chat() {
            return Err(format!(
                "{name} only completes code: choose a profile that follows prompts in Settings › AI Prompts"
            ));
        }
        let config = profile.config(&self.suggestions);
        if let Some(missing) = config.missing() {
            return Err(format!("{name}: {missing}"));
        }
        Ok((config, name))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ai_prompts::Prompt;
    use crate::settings::{Local, ProviderKind, Settings, Suggestions};

    fn profile(id: &str, name: &str, kind: ProviderKind) -> Profile {
        Profile {
            id: id.into(),
            name: name.into(),
            kind,
            ..Profile::default()
        }
    }

    fn grok() -> Profile {
        Profile {
            endpoint: "https://api.x.ai/v1".into(),
            api_key: "k".into(),
            model: "grok-4.7".into(),
            cloud_ok: true,
            ..profile("grok", "Grok", ProviderKind::Chat)
        }
    }

    fn local(id: &str, name: &str, model: &str) -> Profile {
        Profile {
            local: Local {
                model: model.into(),
                custom_path: String::new(),
            },
            ..profile(id, name, ProviderKind::Local)
        }
    }

    #[test]
    fn config_fills_the_kinds_slot() {
        let s = grok().config(&Suggestions::default());
        assert_eq!(s.provider(), Some(ProviderKind::Chat));
        assert_eq!(s.endpoint, "https://api.x.ai/v1");
        assert_eq!(s.api_key, "k");
        assert_eq!(s.model, "grok-4.7");
        assert!(s.cloud_agreed());
        assert_eq!(s.missing(), None);

        let claude = Profile {
            api_key: "a".into(),
            model: "claude-sonnet-5-5".into(),
            ..profile("claude", "Claude", ProviderKind::Anthropic)
        };
        let s = claude.config(&Suggestions::default());
        assert_eq!(s.provider(), Some(ProviderKind::Anthropic));
        assert_eq!(s.anthropic.api_key, "a");
        assert_eq!(s.anthropic.model, "claude-sonnet-5-5");
        assert!(!s.cloud_agreed());
    }

    #[test]
    fn ids_are_unique() {
        assert_eq!(unique_id("Qwen Fast", &[]), "qwen-fast");
        let taken = [local("qwen-fast", "Qwen Fast", "")];
        assert_eq!(unique_id("Qwen Fast", &taken), "qwen-fast-2");
        assert_eq!(unique_id("  ", &[]), "profile");
        assert_eq!(unique_id("Qwen2.5-Coder 0.5B", &[]), "qwen2-5-coder-0-5b");
    }

    #[test]
    fn completion_model_cannot_answer_prompts() {
        assert!(!local("f", "Fast", "qwen2.5-coder-0.5b").can_chat());
        assert!(local("c", "Custom", "custom").can_chat());
        assert!(!profile("fim", "FIM", ProviderKind::Fim).can_chat());
        assert!(profile("apple", "Apple", ProviderKind::Apple).can_chat());
        assert!(grok().can_chat());
    }

    #[test]
    fn missing_profile_says_choose_one() {
        let settings = Settings::default();
        let p = Prompt {
            profile: "gone".into(),
            ..Prompt::default()
        };
        assert_eq!(
            settings.prompt_config(&p).unwrap_err(),
            "Choose a profile in Settings › AI Prompts"
        );
        assert_eq!(
            settings.prompt_config(&Prompt::default()).unwrap_err(),
            "Choose a profile in Settings › AI Prompts"
        );
    }

    #[test]
    fn prompt_falls_back_to_the_default() {
        let mut settings = Settings::default();
        let claude = Profile {
            api_key: "a".into(),
            cloud_ok: true,
            ..profile("claude", "Claude", ProviderKind::Anthropic)
        };
        settings.ai_profiles = vec![grok(), claude];
        settings.ai.profile = "grok".into();
        let (config, name) = settings.prompt_config(&Prompt::default()).unwrap();
        assert_eq!(name, "Grok");
        assert_eq!(config.provider(), Some(ProviderKind::Chat));
        let own = Prompt {
            profile: "claude".into(),
            ..Prompt::default()
        };
        let (config, name) = settings.prompt_config(&own).unwrap();
        assert_eq!(name, "Claude");
        assert_eq!(config.provider(), Some(ProviderKind::Anthropic));
    }

    #[test]
    fn prompt_config_says_what_a_profile_still_needs() {
        let mut settings = Settings::default();
        settings.ai_profiles = vec![
            local("fast", "Qwen Fast", "qwen2.5-coder-0.5b"),
            profile("claude", "Claude", ProviderKind::Anthropic),
        ];
        settings.ai.profile = "fast".into();
        assert_eq!(
            settings.prompt_config(&Prompt::default()).unwrap_err(),
            "Qwen Fast only completes code: choose a profile that follows prompts in Settings › AI Prompts"
        );
        settings.ai.profile = "claude".into();
        assert_eq!(
            settings.prompt_config(&Prompt::default()).unwrap_err(),
            "Claude: Add your Anthropic API key in Settings › AI Profiles"
        );
    }

    #[test]
    fn suggestions_use_their_profile() {
        let mut settings = Settings::default();
        settings.ai_profiles = vec![local("qwen-fast", "Qwen Fast", "qwen2.5-coder-0.5b")];
        settings.suggestions.enabled = true;
        settings.suggestions.profile = "qwen-fast".into();
        let s = settings.suggestions_config();
        assert_eq!(s.provider(), Some(ProviderKind::Local));
        assert_eq!(s.local.model, "qwen2.5-coder-0.5b");
        assert!(s.enabled);
        settings.suggestions.profile = "gone".into();
        assert_eq!(settings.suggestions_config().provider(), None);
    }

    #[test]
    fn debug_hides_the_key() {
        assert!(!format!("{:?}", grok()).contains("\"k\""));
    }
}
