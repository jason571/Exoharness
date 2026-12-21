// Copyright (C) 2026 Jason Yang <flyangqn@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-only
// Commercial licensing: contact flyangqn@gmail.com.

use super::{RegistryAccess, actor_valid, find, mutable, now};
use crate::{PostgresStore, Result, StoreError};
use exoharness_contracts::capability::{CapabilityKind, HealthStatus, PermissionDecision};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
impl PostgresStore {
    pub fn observe_capability(
        &self,
        access: &RegistryAccess,
        id: &str,
        expected: i64,
        tools: Option<&[Value]>,
        server_info: &Value,
        actor: &str,
    ) -> Result<()> {
        actor_valid(actor)?;
        let time = now()?;
        let mut connection = self.connection()?;
        let mut tx = connection.transaction()?;
        let record = mutable(&mut tx, access, id, expected)?;
        if record.manifest.kind() != CapabilityKind::McpServer {
            return Err(StoreError::Invalid(
                "only MCP discovery has protocol schema evidence",
            ));
        }
        let allowed:i64=tx.query_one("SELECT COUNT(*) FROM capability_permissions WHERE capability_id=$1 AND decision=$2",&[&id,&PermissionDecision::Allow.as_str()])?.get(0);
        if allowed != record.manifest.permissions.len() as i64 {
            return Err(StoreError::NotAuthorized);
        }
        let ready = tools.is_some_and(|items| !items.is_empty());
        let status = if ready {
            HealthStatus::Healthy
        } else {
            HealthStatus::Unavailable
        };
        tx.execute("UPDATE capability_health SET status=$2,message=$3,checked_at=$4 WHERE capability_id=$1",&[&id,&status.as_str(),&if ready{"标准MCP初始化及工具发现通过"}else if tools.is_some(){"MCP已连接，工具目录为空，请检查服务并重新验证"}else{"标准MCP连接或工具发现未完成"},&time])?;
        if let Some(tools) = tools {
            if tools.len() > 1024
                || !server_info.is_object()
                || tools.iter().any(|tool| {
                    !tool.is_object() || !tool.get("inputSchema").is_some_and(Value::is_object)
                })
            {
                return Err(StoreError::Invalid("invalid MCP discovery evidence"));
            }
            let encoded = serde_json::to_string(tools)?;
            let info = serde_json::to_string(server_info)?;
            if encoded.len() > 8 * 1024 * 1024 || info.len() > 1024 * 1024 {
                return Err(StoreError::Invalid("discovery evidence exceeds limit"));
            }
            let digest = format!("{:x}", Sha256::digest(encoded.as_bytes()));
            tx.execute("INSERT INTO capability_discovery(capability_id,revision,schema_digest,tools_json,server_info_json,observed_at) VALUES($1,$2,$3,$4,$5,$6) ON CONFLICT(capability_id,revision) DO UPDATE SET schema_digest=EXCLUDED.schema_digest,tools_json=EXCLUDED.tools_json,server_info_json=EXCLUDED.server_info_json,observed_at=EXCLUDED.observed_at",&[&id,&expected,&digest,&encoded,&info,&time])?;
        }
        tx.execute("INSERT INTO registry_audit(actor,action,capability_id,details_json,created_at) VALUES($1,'capability.observed',$2,$3,$4)",&[&actor,&id,&json!({"revision":expected,"status":status,"tool_count":tools.map(|tools|tools.len())}).to_string(),&time])?;
        tx.commit()?;
        Ok(())
    }
    pub fn discovered_tools(&self, access: &RegistryAccess, id: &str) -> Result<Vec<Value>> {
        let mut connection = self.connection()?;
        let record = find(&mut *connection, access, id, false)?;
        drop(connection);
        Ok(self
            .discovered_batch(access, &[(record.id.clone(), record.revision)])?
            .remove(&record.id)
            .unwrap_or_default())
    }

    /// The overview needs counts only. Keep large tool definitions in PostgreSQL
    /// and verify the same revision, health, scope and stored digest as dispatch.
    pub fn discovered_counts(
        &self,
        access: &RegistryAccess,
        requested: &[(String, i64)],
    ) -> Result<std::collections::BTreeMap<String, usize>> {
        let mut counts = std::collections::BTreeMap::new();
        for row in self.discovery_rows(access,requested,
            "json_array_length(d.tools_json::json), encode(sha256(convert_to(d.tools_json,'UTF8')),'hex')=d.schema_digest")? {
            if !row.get::<_,bool>(1) { return Err(StoreError::Decode); }
            let count:i32=row.get(0);
            if count>0 {counts.insert(row.get(2),count as usize);}
        }
        Ok(counts)
    }

    fn discovery_rows(
        &self,
        access: &RegistryAccess,
        requested: &[(String, i64)],
        projection: &'static str,
    ) -> Result<Vec<postgres::Row>> {
        if requested.is_empty() {
            return Ok(Vec::new());
        }
        let (ids, revisions): (Vec<_>, Vec<_>) = requested.iter().cloned().unzip();
        let mut conn = self.connection()?;
        Ok(conn.query(&format!("SELECT {projection},c.id
            FROM unnest($1::text[], $2::bigint[]) AS wanted(id,revision)
            JOIN capabilities c ON (c.id,c.revision)=(wanted.id,wanted.revision)
            JOIN capability_health h ON h.capability_id=c.id AND h.status='healthy'
            JOIN capability_discovery d ON (d.capability_id,d.revision)=(c.id,c.revision)
            WHERE $3::text IS NULL OR c.scope_kind='global' OR (c.scope_kind='user' AND c.scope_key=$3)"),
            &[&ids,&revisions,&access.owner()])?)
    }

    /// Match every captured revision against the current registry in a single
    /// statement. A concurrent rotation must not bind new tools to an old Run.
    pub fn discovered_batch(
        &self,
        access: &RegistryAccess,
        requested: &[(String, i64)],
    ) -> Result<std::collections::BTreeMap<String, Vec<Value>>> {
        let mut result = std::collections::BTreeMap::new();
        let rows = self.discovery_rows(access, requested, "d.tools_json,d.schema_digest")?;
        for row in rows {
            let encoded: String = row.get(0);
            let digest: String = row.get(1);
            if format!("{:x}", Sha256::digest(encoded.as_bytes())) != digest {
                return Err(StoreError::Decode);
            }
            let value = exoharness_contracts::strict_json::parse(&encoded)
                .map_err(|_| StoreError::Decode)?;
            let Value::Array(items) = value else {
                return Err(StoreError::Decode);
            };
            if !items.is_empty() {
                result.insert(row.get(2), items);
            }
        }
        Ok(result)
    }
}
