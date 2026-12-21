// Copyright (C) 2026 Jason Yang <flyangqn@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-only
// Commercial licensing: contact flyangqn@gmail.com.

use crate::{Catalog, Result, ToolError, admission};
use exoharness_artifacts::Artifacts;
use exoharness_contracts::capability::{CapabilitySpec, StoredCapability};
use exoharness_core::services::Service;
use exoharness_identity::{AuthStore, UserCapabilityPolicy};
use exoharness_mcp::Mcp;
use exoharness_model_runtime::ModelRuntime;
use exoharness_registry::Registry;
use exoharness_sandbox::Sandbox;
use exoharness_skills::Skills;
use exoharness_storage_postgres::RegistryAccess;
use serde_json::Value;
use std::sync::Arc;

pub struct ToolRuntime {
    pub identity: Option<Arc<exoharness_identity::AuthStore>>,
    pub execution: exoharness_storage_postgres::PostgresStore,
    pub registry: Arc<Registry>,
    pub skills: Arc<Skills>,
    pub mcp: Arc<Mcp>,
    pub sandbox: Option<Arc<Sandbox>>,
    pub artifacts: Arc<Artifacts>,
    pub model_runtime: Option<Arc<ModelRuntime>>,
}
impl Service for ToolRuntime {
    const KEY: &'static str = "tool-runtime";
}
pub struct DispatchResult {
    pub value: Value,
    pub executed: bool,
    pub failed: bool,
    pub artifacts: Vec<Value>,
}
// Static credentials can have no identity row. Once a catalog was built for
// a registered account, losing that account must never restore default access.
fn policy(identity: Option<&AuthStore>, owner: &str) -> Result<Option<UserCapabilityPolicy>> {
    identity
        .map(|store| store.user_capability_policy(owner))
        .transpose()
        .map(Option::flatten)
        .map_err(|_| ToolError::Storage)
}

fn restrict(profile: &mut Value, grants: Option<UserCapabilityPolicy>) {
    if let Some(grants) = grants {
        for (kind, enabled) in [
            ("skills", grants.use_skills),
            ("mcp", grants.use_mcp),
            ("tools", grants.use_tools),
        ] {
            if !enabled
                && let Some(access) = profile.get_mut("access").and_then(Value::as_object_mut)
            {
                access.remove(kind);
            }
        }
    }
}

#[cfg(test)]
#[path = "../tests/unit/account_policy.rs"]
mod account_policy;

impl ToolRuntime {
    pub async fn recheck_policy(&self, catalog: &Catalog, owner: &str) -> Result<()> {
        let Some(previous) = catalog.user_policy else {
            return Ok(());
        };
        let uses_mcp = catalog
            .records
            .values()
            .any(|r| matches!(r.manifest.spec, CapabilitySpec::McpServer(_)));
        let uses_skills = catalog
            .records
            .values()
            .any(|r| matches!(r.manifest.spec, CapabilitySpec::Skill(_)));
        let uses_tools = catalog
            .bindings
            .values()
            .any(|b| b.capability == crate::SANDBOX_ID);
        let store = self.identity.clone();
        let owner = owner.to_owned();
        tokio::task::spawn_blocking(move || {
            let live = policy(store.as_deref(), &owner)?.ok_or(ToolError::Authorization)?;
            if uses_mcp && previous.use_mcp && !live.use_mcp
                || uses_skills && previous.use_skills && !live.use_skills
                || uses_tools && previous.use_tools && !live.use_tools
            {
                return Err(ToolError::Authorization);
            }
            Ok(())
        })
        .await
        .map_err(|_| ToolError::Storage)?
    }

    /// Read the existing registered MCP limit after authorization/revision
    /// checks. Native, sandbox and model tools use their own execution paths.
    pub async fn mcp_concurrency(
        &self,
        catalog: &Catalog,
        owner: &str,
        capability: &str,
    ) -> Result<Option<u32>> {
        if !catalog.records.contains_key(capability) {
            return Ok(None);
        }
        let record = self.current(catalog, owner, capability).await?;
        Ok(match record.manifest.spec {
            CapabilitySpec::McpServer(spec) => Some(spec.limits.max_concurrency),
            _ => None,
        })
    }
    pub fn catalog(&self, owner: &str, mut profile: Value) -> Result<Catalog> {
        let grants = policy(self.identity.as_deref(), owner)?;
        restrict(&mut profile, grants);
        let mut catalog = Catalog::load(
            &self.registry,
            &RegistryAccess::User(owner.into()),
            profile,
            self.sandbox.is_some(),
        )?;
        catalog.user_policy = grants;
        if let Some(runtime) = &self.model_runtime {
            catalog.add_models(runtime.speech_models().map_err(|_| ToolError::Storage)?);
        }
        Ok(catalog)
    }
    pub(crate) async fn current(
        &self,
        catalog: &Catalog,
        owner: &str,
        id: &str,
    ) -> Result<StoredCapability> {
        let frozen = catalog
            .records
            .get(id)
            .ok_or(ToolError::Authorization)?
            .clone();
        let registry = self.registry.clone();
        let identity = self.identity.clone();
        let registered = catalog.user_policy.is_some();
        let account = owner.to_owned();
        let profile = catalog.profile.clone();
        let access = RegistryAccess::User(owner.into());
        let id = id.to_owned();
        tokio::task::spawn_blocking(move || {
            let live = policy(identity.as_deref(), &account)?;
            if registered && live.is_none() {
                return Err(ToolError::Authorization);
            }
            let live = live.unwrap_or_default();
            let view = registry
                .0
                .dispatch_view(&access, &id)
                .map_err(|_| ToolError::Authorization)?;
            let (kind, enabled) = match view.capability.manifest.spec {
                CapabilitySpec::Skill(_) => ("skills", live.use_skills),
                CapabilitySpec::McpServer(_) => ("mcp", live.use_mcp),
                CapabilitySpec::ToolNode(_) => ("tools", live.use_tools),
            };
            if !enabled
                || !admission::granted(&view)
                || view.capability.revision != frozen.revision
                || view.capability.manifest_digest != frozen.manifest_digest
                || !admission::allowed(&profile, kind, &id)
            {
                return Err(ToolError::Authorization);
            }
            Ok(view.capability)
        })
        .await
        .map_err(|_| ToolError::Storage)?
    }
}
