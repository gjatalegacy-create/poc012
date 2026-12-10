# PoC012 · Kur miratimi i djeshëm mbërrin sot

Një faturë u miratua kur vlente 9 500,00 dhe ishte në shqyrtim. Kur kërkesa mbërrin për ekzekutim, leja është revokuar dhe një shqyrtues e ka vënë faturën në pritje me vlerë 14 200,00. A mundet pronari i regjistrit të shpjegojë çfarë ndodhi, edhe pasi procesi riniset?

Ky PoC i pavarur në Rust përdor një faturë fiktive, një lëshues miratimesh Ed25519 dhe një regjistër lokal SQLite që përfaqëson LedgerX. Skenari vjen nga dokumenti *Edge Case – Stale-State Execution After Approval* i dhënë për këtë projekt. Çelësi i nënshkrimit është një fixture publike për rezultate të përsëritshme. Kufiri i provës është një regjistër i vetëm transaksional. Një shërbim i jashtëm pagese do të duhej të siguronte dhe të provonte kontratën e vet në pikën e shkrimit.

**Rezultati i riverifikimit.** PoC012 kontrollon gjendjen në çastin e shkrimit dhe rindërton dëftesën nga faktet e regjistruara. Modeli i pavarur provoi të 480 historitë e përcaktuara, me 2 400 krahasime pas hapave. Testet në disk verifikojnë edhe ndalimin e procesit dhe rikuperimin. [Formulat, premisat dhe provat](MODEL.md)

## Riprodhimi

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
