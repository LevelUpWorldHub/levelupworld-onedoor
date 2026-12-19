# Compliance checklist

**This is an engineering checklist, not legal advice.** It records which rules we believe apply to OneDoor's actual data, why, and which code control covers each one. Have counsel review before any real deployment. The machine-readable rules map is [`compliance/rules.json`](compliance/rules.json): 18 rules, each with a status, reason, citation, controls and source URL. The Monitor refuses to start if any rule lacks a valid status, reason or https source. Citations were checked on the web on 2026-12-10.

## Data OneDoor handles

- **Public dataset:** program rules, agencies, channels and citations. No personal data.
- **Screening request:** household size, income, state, and yes/no flags (pregnant, child under 5, school-age child, 65+, disability, veteran, has Medicare). There is no name, contact detail, ID, date of birth or location. Nothing is stored by default.
- **Saved case:** opt-in, with explicit consent. Same fields, with size, income and flags encrypted; kept for 30 days.
- **Audit rows:** step metadata, request digests and counts.

Pregnancy and disability flags are health data. That is what drives the Washington My Health My Data Act and GDPR Art. 9 rows below.

## Status by rule

| Rule | Citation | Status | Why |
| --- | --- | --- | --- |
| FTC Act §5 | 15 U.S.C. § 45(a) | **applies** | Our privacy and security claims must be true; SECURITY.md states exactly what is and is not protected. |
| COPPA | 15 U.S.C. §§ 6501–6506; 16 CFR Part 312 | conditional | Not directed to children under 13; it takes only yes/no household flags about children. It applies if a deployment targets kids. |
| HIPAA | 45 CFR Parts 160, 164 | n/a | Level Up World LLC is not a covered entity or business associate, and no PHI comes from one. It becomes relevant if a hospital deploys OneDoor on its own behalf. |
| GLBA / Safeguards Rule | 15 U.S.C. §§ 6801–6809; 16 CFR Part 314 | n/a | OneDoor is not a financial institution. |
| ADA Title II web rule | 42 U.S.C. § 12132; 28 CFR 35 Subpart H, § 35.200 | conditional | Binding if a state or local government provides OneDoor. WCAG 2.1 AA; compliance dates are Apr 26, 2027 and Apr 26, 2028 (extended by 91 FR 20912, Apr 20, 2026). |
| ADA Title III | 42 U.S.C. § 12182 | conditional | Courts differ on websites; same WCAG target. |
| Section 508 | 29 U.S.C. § 794d; 36 CFR Part 1194 | conditional | Applies if a federal agency uses or procures OneDoor. |
| WA My Health My Data Act | RCW 19.373 (.010 definitions, .020 policy, .030 consent, .040 rights, .050 security, .080 geofencing) | **applies** | Pregnancy and disability flags are "consumer health data" once linkable to a person. Government agencies are excluded from "regulated entity". |
| WA breach notification | RCW 19.255.010 (definitions in 19.255.005) | conditional | Triggered by "personal information" (a name plus identifiers such as SSN or ID). OneDoor collects none, and saved fields are encrypted. If identifiers are ever added: notify residents within 30 days, and the Attorney General when more than 500 Washington residents are affected. |
| WA biometric identifiers | RCW 19.375 | n/a | No biometrics are collected. |
| GDPR scope | Reg. (EU) 2016/679 Art. 3(2) | conditional | Applies only if offered to, or monitoring, people in the EU; the controls are built in anyway. |
| GDPR lawful basis, special category | Art. 6(1)(a), Art. 9(2)(a) | conditional | Saved cases need `lawful_basis=consent` and explicit Art. 9 consent. |
| GDPR minimization, storage limitation | Art. 5(1)(c), 5(1)(e), Art. 25 | conditional | Allowlists, no identifiers, nothing stored by default, 30-day retention. |
| GDPR data-subject rights | Arts. 15–22 | conditional | Erasure works through purge; access and export have no endpoint yet (gap). |
| GDPR security | Art. 32 | conditional | Field encryption and the signed ledger. |
| GDPR transfers, SCCs | Arts. 44–49, 46(2)(c); Decision (EU) 2021/914 | conditional | The store is embedded and local, so OneDoor makes no transfer. A hosted US deployment serving EU users needs SCCs or the DPF. |
| EU-US Data Privacy Framework | Decision (EU) 2023/1795 (Jul 10, 2023) | conditional | Hosted deployments only. |
| Council of Europe Convention 108+ | CETS No. 223 | conditional | Binds party states; relevant if OneDoor is deployed there. Its principles match the GDPR controls. |

## Checklist with the enforcing control

- [x] No direct identifiers accepted: the API allowlist plus a `forbidden_pii` list. Violations return 422, are logged, and get a fix proposal.
- [x] Nothing stored by default; a case is saved only with `save_case=true` and consent naming `mhmda` and `gdpr_art9` (MHMDA .030, GDPR Art. 9(2)(a)).
- [x] Sensitive case fields are AES-256-GCM encrypted. A plaintext value found on a scan triggers an `EncryptField` proposal (MHMDA .050, GDPR Art. 32).
- [x] A lawful-basis tag is required on every case; a missing one triggers a `PurgeRecord` proposal (GDPR Art. 6).
- [x] 30-day retention is enforced on every scan; overruns trigger a `PurgeRecord` proposal (GDPR Art. 5(1)(e)).
- [x] Fields outside the case allowlist trigger a `StripField` proposal (GDPR Art. 5(1)(c)).
- [x] Personal-data fields in the public dataset quarantine that record.
- [x] No location, geofencing or biometrics (MHMDA .080, RCW 19.375).
- [x] Audit rows hold digests, never answers, and are signed and hash-chained.
- [x] Every security claim in the docs matches a test (FTC §5).
- [ ] Consumer health data privacy policy page linked from the UI (MHMDA .020). **Gap:** draft text still needed.
- [ ] Self-service access, export and deletion endpoint (MHMDA .040, GDPR Arts. 15/17/20). **Gap:** purge exists in code only.
- [ ] Formal WCAG 2.1 AA audit. The UI has labels, keyboard focus styles, live-region results and text, not just color, for status, but it has not been audited.
- [ ] Key management for hosted use (KMS/HSM) and a written breach-response runbook (RCW 19.255.010).
- [ ] Counsel review.
