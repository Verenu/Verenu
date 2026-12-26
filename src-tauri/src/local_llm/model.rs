use serde::Serialize;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LocalLlmPromptFamily {
    Gemma4,
    Qwen25,
    Phi3,
    Smollm2,
    Granite33,
}

#[derive(Clone, Debug, Serialize)]
pub struct LocalLlmModelInfo {
    pub id: String,
    pub name: String,
    pub description: String,
    pub repo_id: String,
    pub size_mb: u64,
    pub quantization: String,
    pub privacy_label: String,
    pub is_downloaded: bool,
    pub is_downloading: bool,
    pub partial_size: u64,
    pub is_recommended: bool,
    pub prompt_family: LocalLlmPromptFamily,
}

#[derive(Clone, Debug)]
pub struct LocalLlmArtifact {
    pub filename: &'static str,
    pub sha256: Option<&'static str>,
}

#[derive(Clone, Debug)]
pub struct LocalLlmModelManifest {
    pub id: &'static str,
    pub name: &'static str,
    pub description: &'static str,
    pub repo_id: &'static str,
    /// Hugging Face commit the artifact hashes below were taken from.
    pub revision: &'static str,
    pub size_mb: u64,
    pub quantization: &'static str,
    pub privacy_label: &'static str,
    pub artifacts: &'static [LocalLlmArtifact],
    pub primary_artifact: &'static str,
    pub is_recommended: bool,
    pub prompt_family: LocalLlmPromptFamily,
}

impl LocalLlmModelManifest {
    pub fn artifact_url(&self, artifact: &LocalLlmArtifact) -> String {
        format!(
            "https://huggingface.co/{}/resolve/{}/{}",
            self.repo_id, self.revision, artifact.filename
        )
    }

    pub fn final_path(&self, root: &Path) -> PathBuf {
        root.join(self.id)
    }

    pub fn partial_download_path(&self, root: &Path) -> PathBuf {
        root.join(format!("{}.partial", self.id))
    }

    pub fn is_downloaded(&self, root: &Path) -> bool {
        let dir = self.final_path(root);
        dir.is_dir()
            && self
                .artifacts
                .iter()
                .all(|artifact| dir.join(artifact.filename).is_file())
    }

    pub fn partial_size(&self, root: &Path) -> u64 {
        let dir = self.partial_download_path(root);
        if !dir.is_dir() {
            return 0;
        }
        self.artifacts
            .iter()
            .map(|artifact| {
                std::fs::metadata(dir.join(format!("{}.partial", artifact.filename)))
                    .map(|meta| meta.len())
                    .unwrap_or(0)
            })
            .sum()
    }

    pub fn primary_model_path(&self, root: &Path) -> PathBuf {
        self.final_path(root).join(self.primary_artifact)
    }

    pub fn to_info(&self, root: &Path, is_downloading: bool) -> LocalLlmModelInfo {
        LocalLlmModelInfo {
            id: self.id.to_string(),
            name: self.name.to_string(),
            description: self.description.to_string(),
            repo_id: self.repo_id.to_string(),
            size_mb: self.size_mb,
            quantization: self.quantization.to_string(),
            privacy_label: self.privacy_label.to_string(),
            is_downloaded: self.is_downloaded(root),
            is_downloading,
            partial_size: self.partial_size(root),
            is_recommended: if cfg!(target_os = "android") {
                self.id == "qwen2.5-0.5b-instruct"
            } else {
                self.is_recommended
            },
            prompt_family: self.prompt_family,
        }
    }
}

// SHA256 values below are the git-lfs OIDs published by each model's
// Hugging Face repo (fetched from https://huggingface.co/api/models/{repo}/tree/{revision},
// where the LFS `oid` field is the file's SHA256 content hash) — not
// computed locally, since that would require downloading every multi-GB
// file just to populate this table. Update a hash and its manifest's
// `revision` together, then run the ignored
// `pinned_artifacts_match_hugging_face_metadata` test.
//
// The Gemma repos also publish an image projector (mmproj). Cleanup is
// text-only and never loads it, so it is not listed. Older installs may
// still have the file.
const GEMMA_E2B_ARTIFACTS: &[LocalLlmArtifact] = &[LocalLlmArtifact {
    filename: "gemma-4-E2B_q4_0-it.gguf",
    sha256: Some("3646b4c147cd235a44d91df1546d3b7d8e29b547dbe4e1f80856419aa455e6fd"),
}];

const GEMMA_E4B_ARTIFACTS: &[LocalLlmArtifact] = &[LocalLlmArtifact {
    filename: "gemma-4-E4B_q4_0-it.gguf",
    sha256: Some("e8b6a059ba86947a44ace84d6e5679795bc41862c25c30513142588f0e9dba1d"),
}];

const QWEN_05B_ARTIFACTS: &[LocalLlmArtifact] = &[LocalLlmArtifact {
    filename: "qwen2.5-0.5b-instruct-q4_k_m.gguf",
    sha256: Some("74a4da8c9fdbcd15bd1f6d01d621410d31c6fc00986f5eb687824e7b93d7a9db"),
}];

const QWEN_15B_ARTIFACTS: &[LocalLlmArtifact] = &[LocalLlmArtifact {
    filename: "qwen2.5-1.5b-instruct-q4_k_m.gguf",
    sha256: Some("6a1a2eb6d15622bf3c96857206351ba97e1af16c30d7a74ee38970e434e9407e"),
}];

const QWEN_3B_ARTIFACTS: &[LocalLlmArtifact] = &[LocalLlmArtifact {
    filename: "qwen2.5-3b-instruct-q4_k_m.gguf",
    sha256: Some("626b4a6678b86442240e33df819e00132d3ba7dddfe1cdc4fbb18e0a9615c62d"),
}];

const QWEN_7B_ARTIFACTS: &[LocalLlmArtifact] = &[
    LocalLlmArtifact {
        filename: "qwen2.5-7b-instruct-q4_k_m-00001-of-00002.gguf",
        sha256: Some("dfce12e3862a5283ccfb88221b48480e58745165de856439950d0f22590580db"),
    },
    LocalLlmArtifact {
        filename: "qwen2.5-7b-instruct-q4_k_m-00002-of-00002.gguf",
        sha256: Some("539cf93f78e887edea1c04e2d7d8cdaca9d01dae9c9025bcb8accbe29df3d72a"),
    },
];

const PHI3_ARTIFACTS: &[LocalLlmArtifact] = &[LocalLlmArtifact {
    filename: "Phi-3-mini-4k-instruct-q4.gguf",
    sha256: Some("8a83c7fb9049a9b2e92266fa7ad04933bb53aa1e85136b7b30f1b8000ff2edef"),
}];

const SMOLLM2_360M_ARTIFACTS: &[LocalLlmArtifact] = &[LocalLlmArtifact {
    filename: "smollm2-360m-instruct-q8_0.gguf",
    sha256: Some("48ab3034d0dd401fbc721eb1df3217902fee7dab9078992d66431f09b7750201"),
}];

const SMOLLM2_17B_ARTIFACTS: &[LocalLlmArtifact] = &[LocalLlmArtifact {
    filename: "smollm2-1.7b-instruct-q4_k_m.gguf",
    sha256: Some("decd2598bc2c8ed08c19adc3c8fdd461ee19ed5708679d1c54ef54a5a30d4f33"),
}];

const GRANITE_2B_ARTIFACTS: &[LocalLlmArtifact] = &[LocalLlmArtifact {
    filename: "granite-3.3-2b-instruct-Q4_K_M.gguf",
    sha256: Some("ac71e9e32c0bea919b409c5918f69ca74339854b0319c5065e4e9fb6d95c4852"),
}];

const GRANITE_8B_ARTIFACTS: &[LocalLlmArtifact] = &[LocalLlmArtifact {
    filename: "granite-3.3-8b-instruct-Q4_K_M.gguf",
    sha256: Some("77bcee066a76dcdd10d0d123c87e32c8ec2c74e31b6ffd87ebee49c9ac215dca"),
}];

pub fn built_in_model_manifests() -> Vec<LocalLlmModelManifest> {
    vec![
        LocalLlmModelManifest {
            id: "qwen2.5-1.5b-instruct",
            name: "Qwen 2.5 1.5B Instruct",
            description: "Best small default for local cleanup. Reliable ChatML format, fast, low memory footprint.",
            repo_id: "Qwen/Qwen2.5-1.5B-Instruct-GGUF",
            revision: "91cad51170dc346986eccefdc2dd33a9da36ead9",
            size_mb: 1080,
            quantization: "Q4_K_M",
            privacy_label: "Runs on this device",
            artifacts: QWEN_15B_ARTIFACTS,
            primary_artifact: "qwen2.5-1.5b-instruct-q4_k_m.gguf",
            is_recommended: true,
            prompt_family: LocalLlmPromptFamily::Qwen25,
        },
        LocalLlmModelManifest {
            id: "qwen2.5-3b-instruct",
            name: "Qwen 2.5 3B Instruct",
            description: "Balanced local cleanup model with strong formatting control and good latency — a step up from the 1.5B default when you want more quality.",
            repo_id: "Qwen/Qwen2.5-3B-Instruct-GGUF",
            revision: "7dabda4d13d513e3e842b20f0d435c732f172cbe",
            size_mb: 1960,
            quantization: "Q4_K_M",
            privacy_label: "Runs on this device",
            artifacts: QWEN_3B_ARTIFACTS,
            primary_artifact: "qwen2.5-3b-instruct-q4_k_m.gguf",
            is_recommended: true,
            prompt_family: LocalLlmPromptFamily::Qwen25,
        },
        LocalLlmModelManifest {
            id: "phi-3-mini-4k-instruct",
            name: "Phi-3 Mini 4K Instruct",
            description: "Compact Microsoft model with good cleanup reliability and a short context window.",
            repo_id: "microsoft/Phi-3-mini-4k-instruct-gguf",
            revision: "a64113399c2f6b8ad3e11c394733a2ddadaa7f33",
            size_mb: 2280,
            quantization: "Q4",
            privacy_label: "Runs on this device",
            artifacts: PHI3_ARTIFACTS,
            primary_artifact: "Phi-3-mini-4k-instruct-q4.gguf",
            is_recommended: true,
            prompt_family: LocalLlmPromptFamily::Phi3,
        },
        LocalLlmModelManifest {
            id: "gemma-4-e2b",
            name: "Gemma 4 E2B",
            description: "Not recommended for now — this curated GGUF conversion has shown reliability issues in testing (malformed tokenizer metadata, inconsistent output length). Try a Qwen or Phi-3 model above instead.",
            repo_id: "google/gemma-4-E2B-it-qat-q4_0-gguf",
            revision: "69536a21d70340464240401ba38223d805f6a709",
            size_mb: 1640,
            quantization: "Q4_0",
            privacy_label: "Runs on this device",
            artifacts: GEMMA_E2B_ARTIFACTS,
            primary_artifact: "gemma-4-E2B_q4_0-it.gguf",
            is_recommended: false,
            prompt_family: LocalLlmPromptFamily::Gemma4,
        },
        LocalLlmModelManifest {
            id: "gemma-4-e4b",
            name: "Gemma 4 E4B",
            description: "Not recommended for now — same tokenizer metadata issues as Gemma 4 E2B, just at a larger size. Try a Qwen or Phi-3 model above instead.",
            repo_id: "google/gemma-4-E4B-it-qat-q4_0-gguf",
            revision: "7edc6763a77bbca236126a361613b834c5ea0f7a",
            size_mb: 3260,
            quantization: "Q4_0",
            privacy_label: "Runs on this device",
            artifacts: GEMMA_E4B_ARTIFACTS,
            primary_artifact: "gemma-4-E4B_q4_0-it.gguf",
            is_recommended: false,
            prompt_family: LocalLlmPromptFamily::Gemma4,
        },
        LocalLlmModelManifest {
            id: "qwen2.5-0.5b-instruct",
            name: "Qwen 2.5 0.5B Instruct",
            description: "Tiny fallback for weak machines. Faster, but needs stricter cleanup prompting.",
            repo_id: "Qwen/Qwen2.5-0.5B-Instruct-GGUF",
            revision: "9217f5db79a29953eb74d5343926648285ec7e67",
            size_mb: 430,
            quantization: "Q4_K_M",
            privacy_label: "Runs on this device",
            artifacts: QWEN_05B_ARTIFACTS,
            primary_artifact: "qwen2.5-0.5b-instruct-q4_k_m.gguf",
            is_recommended: false,
            prompt_family: LocalLlmPromptFamily::Qwen25,
        },
        LocalLlmModelManifest {
            id: "qwen2.5-7b-instruct",
            name: "Qwen 2.5 7B Instruct",
            description: "Largest Qwen pick in the curated catalog. Good quality, much heavier download.",
            repo_id: "Qwen/Qwen2.5-7B-Instruct-GGUF",
            revision: "bb5d59e06d9551d752d08b292a50eb208b07ab1f",
            size_mb: 4680,
            quantization: "Q4_K_M",
            privacy_label: "Runs on this device",
            artifacts: QWEN_7B_ARTIFACTS,
            primary_artifact: "qwen2.5-7b-instruct-q4_k_m-00001-of-00002.gguf",
            is_recommended: false,
            prompt_family: LocalLlmPromptFamily::Qwen25,
        },
        LocalLlmModelManifest {
            id: "smollm2-360m-instruct",
            name: "SmolLM2 360M Instruct",
            description: "Extreme low-end option. Official repo only ships Q8, so it stays an advanced pick.",
            repo_id: "HuggingFaceTB/SmolLM2-360M-Instruct-GGUF",
            revision: "593b5a2e04c8f3e4ee880263f93e0bd2901ad47f",
            size_mb: 390,
            quantization: "Q8_0",
            privacy_label: "Runs on this device",
            artifacts: SMOLLM2_360M_ARTIFACTS,
            primary_artifact: "smollm2-360m-instruct-q8_0.gguf",
            is_recommended: false,
            prompt_family: LocalLlmPromptFamily::Smollm2,
        },
        LocalLlmModelManifest {
            id: "smollm2-1.7b-instruct",
            name: "SmolLM2 1.7B Instruct",
            description: "Sharper than the 360M model while still staying relatively light.",
            repo_id: "HuggingFaceTB/SmolLM2-1.7B-Instruct-GGUF",
            revision: "2d4a76a30b4af41ecd395c35725ac11688d4cfe4",
            size_mb: 1030,
            quantization: "Q4_K_M",
            privacy_label: "Runs on this device",
            artifacts: SMOLLM2_17B_ARTIFACTS,
            primary_artifact: "smollm2-1.7b-instruct-q4_k_m.gguf",
            is_recommended: false,
            prompt_family: LocalLlmPromptFamily::Smollm2,
        },
        LocalLlmModelManifest {
            id: "granite-3.3-2b-instruct",
            name: "Granite 3.3 2B Instruct",
            description: "Compact Granite model with solid cleanup discipline and predictable formatting.",
            repo_id: "ibm-granite/granite-3.3-2b-instruct-GGUF",
            revision: "7cdf86ccd1f1bb3491c9b7017b033f2e51367397",
            size_mb: 1420,
            quantization: "Q4_K_M",
            privacy_label: "Runs on this device",
            artifacts: GRANITE_2B_ARTIFACTS,
            primary_artifact: "granite-3.3-2b-instruct-Q4_K_M.gguf",
            is_recommended: false,
            prompt_family: LocalLlmPromptFamily::Granite33,
        },
        LocalLlmModelManifest {
            id: "granite-3.3-8b-instruct",
            name: "Granite 3.3 8B Instruct",
            description: "Biggest curated local cleanup model. Useful when quality matters more than load time.",
            repo_id: "ibm-granite/granite-3.3-8b-instruct-GGUF",
            revision: "e40e9dd739c7be00fa965c16ce167088190ce114",
            size_mb: 4910,
            quantization: "Q4_K_M",
            privacy_label: "Runs on this device",
            artifacts: GRANITE_8B_ARTIFACTS,
            primary_artifact: "granite-3.3-8b-instruct-Q4_K_M.gguf",
            is_recommended: false,
            prompt_family: LocalLlmPromptFamily::Granite33,
        },
    ]
}

pub fn manifest_by_id(model_id: &str) -> Option<LocalLlmModelManifest> {
    built_in_model_manifests()
        .into_iter()
        .find(|manifest| manifest.id == model_id)
}

pub fn prompt_family_for_model(model_id: &str) -> Option<LocalLlmPromptFamily> {
    manifest_by_id(model_id).map(|manifest| manifest.prompt_family)
}

#[cfg(test)]
mod tests {
    use super::{built_in_model_manifests, manifest_by_id, prompt_family_for_model};
    use std::collections::HashSet;

    #[test]
    fn local_cleanup_catalog_ids_are_unique() {
        let manifests = built_in_model_manifests();
        let mut ids = HashSet::new();
        for manifest in manifests {
            assert!(ids.insert(manifest.id), "duplicate id {}", manifest.id);
            assert!(
                !manifest.artifacts.is_empty(),
                "manifest {} is missing artifacts",
                manifest.id
            );
            assert!(
                manifest
                    .artifacts
                    .iter()
                    .any(|artifact| artifact.filename == manifest.primary_artifact),
                "manifest {} primary artifact missing from artifact list",
                manifest.id
            );
        }
    }

    #[test]
    fn every_local_cleanup_model_resolves_a_prompt_family() {
        for manifest in built_in_model_manifests() {
            assert_eq!(
                prompt_family_for_model(manifest.id),
                Some(manifest.prompt_family),
                "missing family for {}",
                manifest.id
            );
            assert!(manifest_by_id(manifest.id).is_some());
        }
    }

    #[test]
    fn every_local_cleanup_artifact_has_a_well_formed_sha256() {
        for manifest in built_in_model_manifests() {
            for artifact in manifest.artifacts {
                let hash = artifact.sha256.unwrap_or_else(|| {
                    panic!(
                        "{} artifact {} is missing a sha256 checksum",
                        manifest.id, artifact.filename
                    )
                });
                assert_eq!(
                    hash.len(),
                    64,
                    "{} artifact {} sha256 is {} chars, expected 64",
                    manifest.id,
                    artifact.filename,
                    hash.len()
                );
                assert!(
                    hash.chars()
                        .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()),
                    "{} artifact {} sha256 is not lowercase hex: {hash}",
                    manifest.id,
                    artifact.filename
                );
            }
        }
    }

    #[test]
    fn every_local_cleanup_download_is_pinned_to_a_full_commit() {
        for manifest in built_in_model_manifests() {
            assert!(
                manifest.revision.len() == 40
                    && manifest
                        .revision
                        .chars()
                        .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()),
                "{} revision is not a full commit: {}",
                manifest.id,
                manifest.revision
            );
            for artifact in manifest.artifacts {
                assert_eq!(
                    manifest.artifact_url(artifact),
                    format!(
                        "https://huggingface.co/{}/resolve/{}/{}",
                        manifest.repo_id, manifest.revision, artifact.filename
                    )
                );
                assert!(!manifest.artifact_url(artifact).contains("resolve/main"));
            }
        }
    }

    #[test]
    fn gemma_counts_as_installed_with_or_without_the_old_image_file() {
        let root =
            std::env::temp_dir().join(format!("verenu-gemma-installed-{}", std::process::id()));
        for (id, image_file) in [
            ("gemma-4-e2b", "gemma-4-E2B-it-mmproj.gguf"),
            ("gemma-4-e4b", "gemma-4-E4B-it-mmproj.gguf"),
        ] {
            let manifest = manifest_by_id(id).unwrap();
            let files: Vec<_> = manifest.artifacts.iter().map(|a| a.filename).collect();
            assert_eq!(files, [manifest.primary_artifact]);

            let dir = manifest.final_path(&root);
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join(image_file), b"image").unwrap();
            assert!(!manifest.is_downloaded(&root), "{id} has no model file");
            std::fs::write(manifest.primary_model_path(&root), b"model").unwrap();
            assert!(manifest.is_downloaded(&root), "{id} with the image file");
            std::fs::remove_file(dir.join(image_file)).unwrap();
            assert!(manifest.is_downloaded(&root), "{id} without the image file");
        }
        std::fs::remove_dir_all(root).unwrap();
    }

    /// Reads only response headers, so it downloads no model data. Run with:
    /// `cargo test pinned_artifacts_match -- --ignored --nocapture`
    #[tokio::test]
    #[ignore = "requires network access to Hugging Face"]
    async fn pinned_artifacts_match_hugging_face_metadata() {
        // Hugging Face reports the hash on its redirect, not on the CDN response.
        let client = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap();
        for manifest in built_in_model_manifests() {
            for artifact in manifest.artifacts {
                let url = manifest.artifact_url(artifact);
                let response = client.head(&url).send().await.unwrap();
                let header = |name: &str| {
                    response
                        .headers()
                        .get(name)
                        .and_then(|value| value.to_str().ok())
                        .map(|value| value.trim_matches('"').to_string())
                };
                assert_eq!(
                    header("x-linked-etag").as_deref(),
                    artifact.sha256,
                    "{url} returned {}",
                    response.status()
                );
                assert_eq!(header("x-repo-commit").as_deref(), Some(manifest.revision));
                println!("{url} {} bytes", header("x-linked-size").unwrap());
            }
        }
    }
}
