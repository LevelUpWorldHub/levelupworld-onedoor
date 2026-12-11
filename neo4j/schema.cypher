// LevelUpWorld OneDoor: Neo4j AuraDB schema (Neo4j 5 syntax). Idempotent: every statement uses IF NOT EXISTS.
// Applied by scripts/aura_schema.py (dry run by default; --apply needs credentials from env or secrets/aura.env).
// PQ key and envelope metadata (public keys and wrapped blobs only; never secret keys)
CREATE CONSTRAINT pqkey_id IF NOT EXISTS FOR (k:PqKey) REQUIRE k.key_id IS UNIQUE;
CREATE CONSTRAINT keywrap_id IF NOT EXISTS FOR (w:KeyWrap) REQUIRE w.wrap_id IS UNIQUE;
CREATE CONSTRAINT envelope_id IF NOT EXISTS FOR (e:Envelope) REQUIRE e.envelope_id IS UNIQUE;
CREATE INDEX pqkey_alg IF NOT EXISTS FOR (k:PqKey) ON (k.kem_alg, k.sig_alg);
CREATE INDEX envelope_record IF NOT EXISTS FOR (e:Envelope) ON (e.record_id, e.field);
// Compliance structures
CREATE CONSTRAINT jurisdiction_code IF NOT EXISTS FOR (j:Jurisdiction) REQUIRE j.code IS UNIQUE;
CREATE CONSTRAINT rule_id IF NOT EXISTS FOR (r:Rule) REQUIRE r.rule_id IS UNIQUE;
CREATE CONSTRAINT check_id IF NOT EXISTS FOR (c:Check) REQUIRE c.check_id IS UNIQUE;
CREATE CONSTRAINT finding_hash IF NOT EXISTS FOR (f:Finding) REQUIRE f.content_hash IS UNIQUE;
CREATE INDEX rule_status IF NOT EXISTS FOR (r:Rule) ON (r.status);
CREATE INDEX finding_code IF NOT EXISTS FOR (f:Finding) ON (f.code, f.ts_ms);
// Autonomous-operation audit and trajectory (content-hash dedup)
CREATE CONSTRAINT auditrow_hash IF NOT EXISTS FOR (a:AuditRow) REQUIRE a.content_hash IS UNIQUE;
CREATE CONSTRAINT auditrow_seq IF NOT EXISTS FOR (a:AuditRow) REQUIRE a.seq IS UNIQUE;
CREATE CONSTRAINT trajectory_hash IF NOT EXISTS FOR (t:Trajectory) REQUIRE t.content_hash IS UNIQUE;
CREATE CONSTRAINT stresscycle_hash IF NOT EXISTS FOR (s:StressCycle) REQUIRE s.content_hash IS UNIQUE;
CREATE CONSTRAINT deploy_hash IF NOT EXISTS FOR (d:DeploymentDecision) REQUIRE d.content_hash IS UNIQUE;
CREATE INDEX auditrow_kind IF NOT EXISTS FOR (a:AuditRow) ON (a.kind, a.ts_ms);
CREATE INDEX trajectory_step IF NOT EXISTS FOR (t:Trajectory) ON (t.step, t.pass);
// Public benefits graph
CREATE CONSTRAINT program_id IF NOT EXISTS FOR (p:Program) REQUIRE p.id IS UNIQUE;
CREATE CONSTRAINT agency_id IF NOT EXISTS FOR (a:Agency) REQUIRE a.id IS UNIQUE;
CREATE CONSTRAINT document_id IF NOT EXISTS FOR (d:Document) REQUIRE d.id IS UNIQUE;
CREATE CONSTRAINT channel_id IF NOT EXISTS FOR (c:Channel) REQUIRE c.id IS UNIQUE;
CREATE FULLTEXT INDEX program_text IF NOT EXISTS FOR (p:Program) ON EACH [p.name, p.summary];
