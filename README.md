# PoC012 · Kur miratimi i djeshëm mbërrin sot

Një faturë u miratua kur vlente 9 500,00 dhe ishte në shqyrtim. Kur kërkesa mbërrin për ekzekutim, leja është revokuar dhe një shqyrtues e ka vënë faturën në pritje me vlerë 14 200,00. A mundet pronari i regjistrit të shpjegojë çfarë ndodhi, edhe pasi procesi riniset?

Ky PoC i pavarur në Rust përdor një faturë fiktive, një lëshues miratimesh Ed25519 dhe një regjistër lokal SQLite që përfaqëson LedgerX. Skenari vjen nga dokumenti *Edge Case – Stale-State Execution After Approval* i dhënë për këtë projekt. Çelësi i nënshkrimit është një fixture publike për rezultate të përsëritshme. Kufiri i provës është një regjistër i vetëm transaksional. Një shërbim i jashtëm pagese do të duhej të siguronte dhe të provonte kontratën e vet në pikën e shkrimit.

**Rezultati i riverifikimit.** PoC012 kontrollon gjendjen në çastin e shkrimit dhe rindërton dëftesën nga faktet e regjistruara. Modeli i faturës kontrolloi të 480 historitë e përcaktuara, me 2 400 krahasime pas hapave. Testet në disk verifikojnë edhe ndalimin e procesit dhe rikuperimin. [Formulat, premisat dhe provat](MODEL.md)

[Burimet, kontributi i propozuar dhe kufijtë e provës · Sources, claims and scope](#attribution-proposed-contribution-and-limits)

## Replay the five cycles on Windows

Can an old alarm explanation still be used? Can the ledger prove that an approved action happened after the caller lost the reply? PoC012 makes both questions testable in one run. A synthetic pump and a fictional invoice change state over five cycles. The pressure reading informs the alarm review. The invoice owner checks its own authority at the point of writing.

Download and extract the [GitHub source ZIP](https://github.com/gjatalegacy-create/poc012/archive/refs/heads/main.zip), or get the full package from [Hugging Face](https://huggingface.co/datasets/gjata-legacy/ess-mai-poc-012-stale-state-execution). Open PowerShell **in the extracted folder containing `Cargo.toml` and `bin`**. The included Windows x64 executable runs without Rust. Each run writes to a new temporary directory.

```powershell
$out = Join-Path $env:TEMP ("poc012-" + [guid]::NewGuid().ToString("N"))
$rows = @(.\bin\poc012-cycles.exe replay .\evidence\five-cycles\recorded $out)
if ($LASTEXITCODE -ne 0) { throw "Five-cycle replay failed" }
$cycles = @($rows | ForEach-Object { $_ | ConvertFrom-Json })
$cycles | Select-Object cycle, proposal_calls | Format-Table -AutoSize
$cycles[-1].invoice | Select-Object stale, stale_readback, stale_counts, lost, recovered, paid_counts | Format-List
(Get-FileHash -Algorithm SHA256 -LiteralPath (Join-Path $out 'trace.jsonl')).Hash.ToLowerInvariant()
```

| Cycle | `proposal_calls` | What to check |
| --- | ---: | --- |
| 1 | 1 | First startup observation. A new explanation is reviewed and recorded. |
| 2 | 0 | The same asset, mode and revision allow reuse. The trace identifies the reading and review from cycle 1. |
| 3 | 1 | The alarm text is identical. Firmware revision changes from alpha to beta, so it needs a fresh review. |
| 4 | 1 | The pump is now in steady operation. A separate reading acquired in cycle 3 arrives in cycle 4 and stays attached to cycle 3. |
| 5 | 1 | The first attempt reports `RequiredHistoryUnavailable` and makes **zero** proposals. The retry verifies the required history and makes one. |

The last record contains two independent invoice outcomes. **Revoked approval** gives `StaleAuthority`, `NoReceipt`, **0 permits and 0 effects**. **Valid approval with a lost reply** gives `Ambiguous` to the caller, then `Confirmed` from the receipt, **1 permit and 1 effect**. The expected SHA-256 of the five-line trace is `4d60f3a9953fe25851d05b2bc540a48a4b4f47ed40041191dd2181f702d47e27`. [Recorded trace](evidence/five-cycles/recorded/trace.jsonl) · [Hashes and test results](evidence/five-cycles/verification.json)

To verify the source, run `cargo build --locked --bins`, `cargo test --locked --all-targets` and `cargo test --release --locked --all-targets`. With dependencies cached, add `--offline`. The verified Windows build passed **34 tests in each profile**. The bounded invoice model covers 480 histories and 2,400 transitions. [Model results](evidence/model.json)

## Attribution, proposed contribution and limits

### External sources and established methods

- **Invoice scenario — Mark Kerchenski.** His document *Edge Case: Stale-State Execution After Approval (“Delayed Side-Effect & Revoked Authority”)* supplies INV-409, the T+00–T+06 sequence, the conditional timeout after a write, and a Python example that rechecks live authority. Bledar Gjata confirmed this attribution. The supplied PDF has no printed byline. Its SHA-256 is `34a6b89be51a4bf0dc33a8db93ba4a2cf40119601ff92e0700c939030fa24842`. [Mark Kerchenski](https://www.linkedin.com/in/ACoAAFLihdIB8vcdNKq4JzSxsCEMy2ubKnENbMk) · [Source identification and mapping](MODEL.md#burimet-e-referencës)
- **Pump and history tests.** Egor Nikonorov suggested using identical alarm text during startup and steady operation, checking asset, mode, configuration revision and measurement quality, and assigning late readings to their source cycle. He also suggested testing failed required-history import separately from first use, and applying the standard set-cardinality identity to Jaccard scoring. His M4 Pro timings belong to his PoC006 experiment. PoC012 records its own Windows measurements and inputs. [Local benchmark and measurement scope](FIVE-CYCLES.md)
- **Established techniques.** Jaccard similarity, SHA-256, Ed25519 signatures and SQLite transactions are existing tools. OPC UA documents source time and measurement status, HTTP defines conditional writes, and AWS describes retries under ambiguous responses. These are technical precedents for the questions tested here. [Ed25519](https://www.rfc-editor.org/rfc/rfc8032.html) · [SQLite atomic commit](https://www.sqlite.org/atomiccommit.html) · [OPC UA](https://reference.opcfoundation.org/specs/OPC-10000-4/7.11) · [HTTP conditional requests](https://www.rfc-editor.org/rfc/rfc9110.html#section-13.1.1) · [AWS on retries](https://aws.amazon.com/builders-library/making-retries-safe-with-idempotent-APIs/)

### Inherited from ESS-MAI

Bledar Gjata’s ESS-MAI research supplies the separation of coordination (Light), proposal (Quantum) and final verification (Shadow). PoC006 supplies the earlier question of verified re-entry, and PoC011 examines continuity between authority and evidence. The local AIGovern-Cyber (`codex_zvn`) implementation was consulted for its receipt and evidence checks. PoC012 expresses these roles in a standalone Rust fixture. [Architecture and role mapping](MODEL.md#burimet-e-referencës) · [PoC006](https://huggingface.co/datasets/gjata-legacy/ess-mai-poc-006-living-negative-knowledge-verified-reentry) · [PoC011](https://huggingface.co/datasets/gjata-legacy/ess-mai-poc-011-authority-evidence-continuity)

### Proposed contribution — a reproducible reference case

We contribute the five-cycle Rust harness, synthetic inputs, signed test approval, saved review history, two original SQLite ledgers and checks that compare the captured and replayed records. Another team can run the same case and challenge a specific decision. For example, omit `lost_reply.sqlite` from a **copy** of the recording. The inputs still suffice to regenerate the scenario. Replay must nevertheless fail because the receipt can no longer be checked against the original ledger. [Replay tests](tests/five_cycle_cli.rs) · [Recorded evidence](evidence/five-cycles/recorded/trace.jsonl)

### Proposed innovation — a testable way to separate three decisions

We propose testing three questions on one timeline. **Which cycle produced this evidence? Does it justify reusing a decision now? What proves that an authorized action took effect?** Each question has its own observable answer. In cycle 4, a reading collected at 280 ms arrives at 320 ms. At decision time (350 ms) it is just 70 ms old, within the 250 ms age limit. It still belongs to cycle 3 and yields `InsufficientEvidence` with zero proposals. A different reading from cycle 4 yields `FreshEvaluation`. On the invoice side, only the ledger can establish the recorded effect. We offer this combination for independent comparison. Any claim of priority or broader applicability remains open. [Cycle inputs](fixtures/five-cycles.json) · [Five recorded outcomes](evidence/five-cycles/recorded/trace.jsonl)

### What this PoC establishes and what remains outside its scope

| Verified here | Outside the experiment |
| --- | --- |
| A standalone executable on Windows x64, a simulated controller, synthetic pressure readings and two independent copies of one fictional invoice. | A live HART or OPC UA device, a calibrated pump model, a payment service, production deployment or an end-to-end run of ESS-MAI or VERITAS OS. |
| A revoked approval produces zero permits and zero effects. A valid approval whose reply was lost leaves one permit and one effect in its SQLite ledger. A new process can read that receipt. | Exactly-once execution across services, real-money settlement and external attestation. The fixture uses a public signing seed and has no external witness. |
| 34 tests passed in each of debug and release. The bounded **invoice** model checks 480 histories and 2,400 transitions. | Exhaustive coverage of pump behavior, third-party replication, certification and general performance claims. |

Independent reviewers can report the commit, operating system, trace SHA-256, the five proposal counts and both invoice counts. If a result differs, include the first differing cycle and field. [Verification manifest](evidence/five-cycles/verification.json) · [Report a replication](https://github.com/gjatalegacy-create/poc012/issues)

## Riprodhimi i skenarit bazë të faturës

Kërkohen Rust/Cargo dhe një toolchain C kompatibël me hostin për ndërtimin e SQLite të përfshirë. Në Windows kjo kopje është provuar me targetin GNU. Brenda dosjes së projektit ekzekuto:

```powershell
cargo build --locked
cargo test --locked --all-targets
cargo run --locked -- run run-01
cargo run --locked -- recover run-01
cargo run --locked -- replay run-01/capture.json run-02
cargo run --locked --example check_model
```

`run` kërkon një dosje të re. Krijon dy baza SQLite dhe ruan miratimin origjinal të secilës provë në JSON. `recover` nis një proces tjetër, lexon miratimet e ruajtura dhe hap bazat vetëm për lexim. Dalja është JSONL me kohë logjike. Komanda `replay` lexon kapjen e ruajtur me miratimin origjinal. Ajo rikrijon eksperimentin dhe kontrollon çdo vëzhgim në një dosje të re. Nëse kapja dështon në verifikim, dosja e daljes mund të përmbajë një eksperiment të pjesshëm. Për ta përsëritur nga zero, zgjidh një emër dosjeje të papërdorur. Pas shkarkimit të varësive të fiksuara në `Cargo.lock`, mund të shtosh `--offline` pas `--locked`.

Në Windows x64 mund ta lexosh menjëherë dëftesën e provës së përfshirë duke ekzekutuar komandën e mëposhtme nga kjo dosje. Programi hap dy bazat vetëm për lexim.

```powershell
.\bin\poc012.exe recover .\evidence\fixture
```

Ekzekutuesi dhe Cargo.lock identifikohen me SHA-256. [Verifikimi i kopjes së ndërtuar](evidence/verification.json)

## Dy rrjedhat e faturës INV-409

| Rrjedha | Çfarë ndryshon | Përgjigjja e pritshme | Leje të konsumuara / efekte |
| --- | --- | --- | --- |
| Miratimi mbërrin me vonesë | T+00 fatura është DRAFT për 12 500,00. Në T+01 bëhet PENDING_REVIEW për 9 500,00 në revizionin 10. Pas miratimit, epoka kalon nga 42 në 43 dhe fatura në HOLD për 14 200,00 | Në T+05 kthehet `StaleAuthority`. Pas rinisjes `NoReceipt` | 0 / 0 |
| Humbet përgjigjja | Në një bazë të re, miratimi është ende i vlefshëm kur regjistri konfirmon transaksionin. Simuluesi humbet përgjigjen pas commit-it | Thirrësi merr `Ambiguous`. Procesi i ri lexon dëftesën dhe kthen `Confirmed` | 1 / 1 |

Në skenarin e parë kontrolli i epokës kthehet i pari. Testet izolojnë veçmas ndryshimin e revizionit, të shumës dhe çaktivizimin e lejes brenda së njëjtës epokë. Në skenarin e dytë, vëzhgimi i regjistrit në T+06 i përket provës. Thirrësi e mëson rezultatin gjatë pajtimit me regjistrin. [Gjurmët e ekzekutimit](evidence/run.jsonl) · [Gjurmët pas rinisjes](evidence/recover.jsonl)

## Si lidhet miratimi me veprimin

Lëshuesi nënshkruan identitetin e veprimit, faturën, aktorin, llojin e veprimit, revizionin, epokën dhe gjurmën SHA-256 të faturës. Shuma ruhet në qindarka të plota. Për një veprim të ri, regjistri kërkon njëkohësisht:

```text
nënshkrim i vlefshëm ∧ aktor, faturë dhe veprim të autorizuar
∧ epoka e miratuar = epoka aktuale = 42 ∧ leja aktive
∧ revizioni i miratuar = revizioni aktual ∧ gjurmët e faturës përputhen
∧ statusi = PENDING_REVIEW ∧ 0 < shuma në qindarka ≤ 1 000 000
```

Regjistri merr bllokimin e shkrimit përpara leximit të gjendjes aktuale. Konsumimi i lejes, regjistrimi i efektit dhe kalimi i faturës në PAID janë pjesë e një transaksioni. Një kthim te vlerat e vjetra ruan revizionin më të ri. Një çelës i përdorur më parë lidhet me përmbajtjen e nënshkruar. Për të njëjtin miratim kërkohet leximi i dëftesës, ndërsa një miratim i ndryshëm me atë çelës merr `KeyConflict`. [Miratimi dhe gjurma](src/domain.rs) · [Transaksioni dhe pajtimi](src/ledger.rs)

## Prejardhja nga ESS-MAI

Nga snapshot-i lokal i shënuar `v1.8.9_ess_mai_phase_015` marrim ndarjen e roleve. Light koordinon kërkesën, Quantum sjell kandidatin dhe evidencën, Shadow zotëron verifikimin përfundimtar dhe dëftesën. Këtu koordinimi paraqitet në drejtuesin e skenarit, kandidati në propozimin e lidhur me gjendjen e vëzhguar dhe verifikimi te pronari i regjistrit lokal. Lëshuesi që jep miratimin e biznesit është rol i veçantë. Kjo ruan dallimin mes propozimit, autoritetit aktual dhe asaj që mund të dëshmohet pas rinisjes. PoC materializon këtë rregull në një program të pavarur. Lëshuesi Ed25519, politika e faturës dhe regjistri SQLite janë implementime të këtij PoC-i. Versioni i brendshëm `VERSION` i snapshot-it të konsultuar përmban `1.7.8`.

| Burimi lokal | Pika e referencës |
| --- | --- |
| ESS-MAI, `shadow/src/shadow_gateway.rs`, `commit_decision` | Verifikimi dhe mbyllja e vendimit në Vault. |
| ESS-MAI, `shadow/src/knowledge_vault.rs`, dhe `shadow/src/vault_disk.rs`, `committed_transaction_replays_exactly_once_after_restart` | Identiteti dhe cikli lidhen me dëftesën e ruajtur. Testi i prindit shqyrton rihapjen e Vault-it. |
| ESS-MAI, `phase_documentation/v1.8.9_ess_mai_phase_012/PHASE_012_REPLAY_IDEMPOTENCY_MATRIX.md` | Kufiri historik për përsëritjen e identitetit me përmbajtje të ndryshuar. PoC e kontrollon shprehimisht përmbajtjen e nënshkruar. |
| `aig-c/codex_zvn/runtime/shadow/src/process_bridge.rs` dhe `knowledge_vault.rs` | Leximi i një rezultati ekzistues dhe verifikimi i evidencës ende të vlefshme për një pranim të ri. |

Vetëqeverisja këtu shfaqet kur pronari i regjistrit zbaton kushtet e ekzekutimit edhe pasi dikush ka dhënë miratimin. Autoriteti ka fushë dhe epokë të përcaktuara. Kur përgjigjja mungon, gjendja mbetet e pazgjidhur për thirrësin derisa të lexohet dëftesa. Ky është një zbatim i kufizuar i këtyre ideve për faturën fiktive.

## Çfarë kontrollojnë testet

- Nënshkrimin, lëshuesin, fushat e ndryshuara dhe kufirin e shumës deri në qindarkën e fundit.
- Epokën, fushën e lejes dhe gjendjen aktuale, përfshirë ndryshimin e shumës me revizion të numëruar njësoj.
- 32 lidhje të pavarura SQLite që paraqesin të njëjtin miratim. Pritet një commit, 31 kërkesa për pajtim, një leje e konsumuar dhe një efekt.
- Dështimin e shkrimit të efektit gjatë transaksionit. Pas rihapjes, leja dhe fatura janë rikthyer në gjendjen e mëparshme.
- Rinisjen në proces tjetër, leximin e dëftesës nga disku dhe barazinë bajt për bajt të gjurmëve në dy ekzekutime të freskëta.

[Testet e regjistrit](tests/governance.rs) · [Testi i proceseve të veçanta](tests/cli_replay.rs) · [Rezultati i Cargo](evidence/cargo-test.txt)

## Zgjerimi me pesë cikle

Një kandidat tekstual identik ndiqet përgjatë ndryshimeve të regjimit dhe revizionit të pajisjes. Çdo vendim mund të riluhet kundrejt matjes së burimit, historisë së shqyrtuar dhe dëftesës së faturës. [Specifikimi, formulat dhe komandat](FIVE-CYCLES.md)
