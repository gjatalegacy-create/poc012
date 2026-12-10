# Pesë cikle për një vendim që mund të ketë humbur kontekstin

Ky zgjerim lidh dy pyetje që kanë pronarë të ndryshëm. A vlen ende shpjegimi i mëparshëm i një matjeje? A lejohet ende veprimi i miratuar mbi faturën? Në çdo cikël mund të ndiqen të dyja përgjigjet, deri te burimi i matjes dhe dëftesa e regjistrit. Rrjedha e faturës dhe modeli i saj kanë specifikimin fillestar te [MODEL.md](MODEL.md).

## Hyrjet dhe rezultatet e pesë cikleve

Kandidati tekstual është identik në të pesë rastet: `review pump pressure alarm`. Vetëm dy cikle kanë një shqyrtim të shënuar nga fixture. Ky shqyrtim pranon një shpjegim sintetik dhe mund të shërbejë si histori. Pompa, sensori, ora dhe regjistri kontabël janë lokalë dhe të simuluar. Programi prodhon kandidatë dhe dëshmi për shqyrtim. Një lidhje HART, komandimi i pompës dhe funksionet e alarmimit të pajisjes do të kërkonin një integrim fizik të veçantë.

| Cikli | Evidenca dhe vendimi mbi historinë | Fatura INV-409 |
| --- | --- | --- |
| 1 | Nisje, pajisja A, revizioni alpha. Nisja e parë lejon histori bosh. Një kandidat i ri shqyrtohet dhe ruhet me matjen. | T+00, DRAFT, 12 500,00. |
| 2 | E njëjta pajisje, regjim dhe revizion. Të dyja matjet janë ende të freskëta dhe përputhen me modelin. Lexohet shqyrtimi i ciklit 1 nga hash-i i tij. | T+01–02, PENDING_REVIEW, 9 500,00. Ruhet miratimi origjinal Ed25519 në epokën 42. |
| 3 | I njëjti tekst dhe regjim, revizioni tani beta. Del kandidat i ri dhe ruhet një shqyrtim për beta. | T+03, epoka shkon në 43 dhe leja pezullohet. |
| 4 | Revizioni beta, regjim i qëndrueshëm. Leximi i besueshëm prej 1 040 Pa ka devijim 4 960 Pa nga referenca sintetike. Kërkohet vlerësim i ri. Një matje e dytë, marrë në ciklin 3 dhe dorëzuar në ciklin 4, identifikohet si evidencë e ciklit 3. | T+04, HOLD, 14 200,00. |
| 5 | Importi i historisë së detyrueshme dështon në tentativën e parë. Numri i kandidatëve të rinj është zero. Një tentativë e dytë verifikon të njëjtën gjurmë të pritshme dhe pastaj prodhon një kandidat për rënien e presionit. | T+05, miratimi i vjetër refuzohet me 0 leje dhe 0 efekte. Në kopjen e veçantë ku miratimi mbeti i vlefshëm, humbja pas commit-it jep `Ambiguous` dhe leximi i dëftesës konfirmon 1/1. |

Kopja e dytë e faturës përfaqëson rastin kushtor T+06 të dokumentit. Dritaret në milisekonda i përkasin orës sintetike të sensorit. T+00–T+07 emërtojnë ngjarjet logjike të faturës. [Hyrjet e provës](fixtures/five-cycles.json) · [Pesë përgjigjet e plota](evidence/five-cycles/recorded/trace.jsonl)

## Si përcaktohet nëse vlen ende një vendim i vjetër

1. **Cikli i burimit.** Matjes i bashkëngjitet dritarja e kontrolluesit $[a_c,b_c)$ sipas ID-së së burimit, ose sipas kohës së marrjes kur ora është e harmonizuar. Disa dritare konkurruese, ID në kundërshtim me kohën e harmonizuar dhe mospërputhje të pajisjes, regjimit ose revizionit refuzohen. Një ID e qartë mund të ruajë origjinën e një matjeje me orë të paharmonizuar për audit. Për ta përdorur në një vendim nevojitet edhe freskia e verifikueshme. Për të njëjtën pajisje, dy dritare ngjitur me të njëjtin regjim ruajnë të njëjtin çast fillimi, edhe kur ndryshon revizioni. Kur regjimi ndryshon, çasti i ri i fillimit duhet të përputhet me kufijtë e vrojtuar. Një interval pa vëzhgime mund të përmbajë një tranzicion. Kur dy dritare të së njëjtës pajisje pretendojnë të njëjtin çast përfundimi si paraardhëse, atribuimi refuzohet në të dyja renditjet.
2. **Freskia dhe cilësia.** Për orët e harmonizuara kërkohet $t_s\le t_a\le t_{now}$ dhe $t_{now}-t_s\le250\,\mathrm{ms}$, me diagnostikë të mirë. $t_s$ është koha e marrjes dhe $t_a$ e mbërritjes. Dritarja aktuale e vendimit duhet të jetë ende e hapur. Parametri 250 ms përkufizon eksperimentin lokal me sensorin sintetik.
3. **Modeli fizik ilustrues.** Për $u=t_s-t_{fillimit\ të\ regjimit}$ në milisekonda, referenca e nisjes është $p^*(u)=1000\,\mathrm{Pa}+(1\,\mathrm{Pa/ms})\min(u,1000\,\mathrm{ms})$. Në regjim të qëndrueshëm përdoret referenca sintetike $6000\,\mathrm{Pa}$. Për ripërdorim kërkohet $|p-p^*|\le100\,\mathrm{Pa}$ për të dyja matjet. Një devijim i madh i matur me besueshmëri hap një kandidat të ri. Vlera e pragut dhe kurba janë të dhëna të eksperimentit dhe nuk janë kalibruar për një pompë reale.
4. **Ngjashmëria brenda kontekstit.** Indeksi kërkon $(\mathrm{asset},\mathrm{mode},\mathrm{revision})$ identik. Pastaj $I=|A\cap B|$, $U=|A|+|B|-I$ dhe vendimi i ripërdorimit kërkon $20I>17U$, me $U>0$. Kjo e mban pragun strikt të pjesës hard në NkGate. Barazia $17/20$ nuk mjafton. Për dy fjali sintetike me etiketa alpha/beta, $15/17\approx0,88235$ e kalon pragun gjuhësor. Revizionet e ndryshme vazhdojnë të kërkojnë shqyrtim më vete.
5. **Historia dhe gjurma e vendimit.** Hyrja e përbashkët verifikon skemën, ciklin paraardhës, numërimin dhe SHA-256 të snapshot-it të detyrueshëm përpara se të prodhohet kandidat. SHA-256 e matjes lidhet me dritaren, fillimin e regjimit, kontekstin, kohën e burimit dhe të mbërritjes, diagnostikën dhe presionin. Hash-i i shqyrtimit lidh tekstin, dispozitën e regjistruar, hash-in e matjes dhe çastin e shqyrtimit. Riluajtja krahasohet me çdo skedar historie dhe me gjurmën e plotë. Besimi te snapshot-i buron nga hash-i i pritshëm i transmetuar nga cikli paraardhës. Burimet e këtij demonstrimi janë fixture lokale, pa dëshmim kriptografik nga një instrument real.

Këto kushte kufizojnë vetëm ripërdorimin e një shqyrtimi të mëparshëm. Vendimi për faturën vazhdon të kërkojë autoritetin aktual dhe transaksionin e pronarit të regjistrit. Në këtë PoC, PRO përfaqësohet nga krijimi lokal i një kandidati të ri pasi kalon kontrolli i historisë. [Metrologjia](src/metrology.rs) · [Hyrja e historisë](src/history_gate.rs) · [Koordinimi](src/bin/poc012-cycles.rs)

## Si ta riprodhosh

Nga dosja e projektit, në PowerShell:

```powershell
.\bin\poc012-cycles.exe run run-cycles-01
.\bin\poc012-cycles.exe replay run-cycles-01 run-cycles-replay-01
```

Për të riluajtur vetëm provën e dorëzuar mund të përdorësh `evidence/five-cycles/recorded` si dosje burimore. Destinacioni duhet të jetë i ri. Nëse riluajtja dështon, ajo mund të lërë të dhëna pune në destinacion. Riluajtja përdor miratimin e ruajtur dhe të njëjtin çelës publik verifikimi. Ajo hap vetëm për lexim edhe të dyja bazat SQLite origjinale dhe krahason gjendjen e faturës, numërimet dhe rezultatin e dëftesës me riluajtjen. Një bazë që mungon ose jep të dhëna të papërputhshme e ndërpret verifikimin. Fixture e nënshkrimit është publike për riprodhim.

```powershell
cargo build --locked --offline --bins
cargo test --locked --offline --all-targets
cargo test --release --locked --offline --all-targets
cargo run --release --locked --offline --example history_bench
```

Për ndërtimin e parë me cache bosh hiq `--offline` që Cargo të marrë varësitë e fiksuara. [Provat e integrimit](tests/five_cycle_cli.rs) · [Rezultatet native](evidence/five-cycles/verification.json)

## Çfarë mat benchmark-u

Shembulli numëron bashkësinë me dy mënyra për të njëjtët 100 000 rekorde paraprakisht të tokenizuara. Përpara matjes krahason numëruesin, emëruesin dhe vendimin në çdo rekord. Pastaj alternon rendin e dy implementimeve dhe raporton medianën e shtatë matjeve në Windows x64. Këto kohë matin skanimin Jaccard. Importi kontrollon gjithë skedarin e historisë, pastaj krahasimi për një vendim kufizohet te grupi i kontekstit. Koha e marrjes së telemetrisë, importi dhe ndërtimi i indeksit janë jashtë benchmark-ut. [Rezultati i ekzekutimit](evidence/five-cycles/jaccard-benchmark.json)

## Si u përdorën referencat

Egor Nikonorov sugjeroi provën me të njëjtin alarm në nisje dhe në regjim të qëndrueshëm, kontrollin e kontekstit dhe cilësisë së matjes, lidhjen e matjes së vonuar me ciklin burimor, si dhe ndarjen e nisjes së parë nga importi i dështuar i historisë së detyrueshme. Ai gjithashtu sugjeroi përdorimin e identitetit të njohur të bashkësive për të llogaritur Jaccard me një kalim më pak. Matjet në M4 Pro që raportoi për PoC006 janë të tij. Numrat e PoC012 vijnë nga ekzekutimi i veçantë në Windows x64. [Matjet e PoC012](evidence/five-cycles/jaccard-benchmark.json)

Në riprodhimin lokal të POC006, `source_core/src/pro_nk_gate.rs` ka pragun strikt dhe numërimin e veçantë të bashkësisë, ndërsa `experiment/src/main.rs` ndalon hyrjen kur historia e detyrueshme nuk është gati. Në snapshot-in lokal të ESS-MAI phase-015, `quantum/src/main.rs` kontrollon gjendjen e importit përpara thirrjes së PRO. Te `aig-c/codex_zvn/runtime/quantum/src/main.rs` ekziston kontrolli përkatës përpara `activate_live`. Referencat janë nga leximi i këtyre kopjeve lokale. Testet e këtij zgjerimi ekzekutojnë hyrjen vendore të PoC012. Statusi i një versioni tjetër upstream mbetet i paverifikuar. [Specifikimi fillestar i faturës](MODEL.md)
