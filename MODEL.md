# Modeli i PoC012 dhe kufiri i provës

Modeli përshkruan një veprim `approve_and_disburse` mbi një faturë fiktive. Autoriteti që zotëron regjistrin ka mundësi të kontrollojë faturën dhe të shkruajë efektin brenda të njëjtit transaksion SQLite. Kjo është një premisë e provës. Një integrim që delegon pagesën përtej këtij transaksioni do të kërkonte një kontratë të veçantë me pronarin e efektit.

## 1. Kur lejohet një veprim i ri

Le të jetë $w=(v,s,c,e,g)$ gjendja e lexuar pasi merret kyçja e shkrimit. $v$ është revizioni, $s$ statusi, $c$ shuma në qindarka, $e$ epoka dhe $g$ leja aktive. $i$ është miratimi i nënshkruar me çelës veprimi $k$. $D(w)$ është SHA-256 i identitetit të faturës, revizionit, statusit dhe shumës. Përbërësit kodohen me gjatësi të përcaktuara dhe një identifikues protokolli. Epoka kontrollohet veçmas nga gjurma e faturës.

$$
A(i,w) = V(i) \land S(i) \land (i.e=e=42) \land g
\land (i.v=v) \land (i.d=D(w))
\land (s=\mathrm{PENDING\_REVIEW}) \land (0<c\le 1{,}000{,}000)
$$

$V$ verifikon Ed25519 me çelësin e besuar. $S$ kërkon aktorin, faturën dhe veprimin e paracaktuar dhe një identitet veprimi të plotësuar. Pragu monetar përfshin saktësisht 10 000,00. Një riemërtim ose kthim te shuma e mëparshme pas ndryshimit nuk rikthen revizionin e miratuar. [Përkufizimi i gjurmëve](src/domain.rs) · [Kontrolli te pronari](src/ledger.rs)

## 2. Ligji i regjistrimit

Për çelësin $k$, $P_k$ numëron lejet e konsumuara dhe $E_k$ efektet e qëndrueshme. Për gjendjet e arritshme përmes API-së së regjistrit,

$$
P_k=E_k\in\{0,1\},\qquad
\Delta P_k=\Delta E_k=\mathbf{1}[\mathrm{commit\ i\ ri\ për\ } k].
$$

Një kërkesë e pranueshme për një çelës të lirë mund të dështojë ende gjatë ruajtjes. Vetëm një commit i suksesshëm shton të dy rreshtat dhe ndryshon faturën në PAID. Një përgjigje e humbur pas commit-it ndikon tek ajo që di thirrësi. [Testet e transaksionit dhe konkurrencës](tests/governance.rs)

## 3. Çfarë provon dëftesa

$B(i)$ është gjurma e mesazhit të miratuar. $B_h$ rindërtohet nga identiteti i veprimit dhe nga fatura, revizioni, shuma dhe epoka e ruajtur në efekt. Rindërtimi përdor parakushtet fikse të këtij formati historik për një veprim të kryer, përfshirë statusin PENDING_REVIEW para pagesës dhe fushën aktive. Për një miratim të autentikuar dhe një çift rreshtash të vlefshëm,

$$
\mathrm{Confirmed}(i)\iff P_k=E_k=1\ \land\ B_P=B_E=B_h=B(i).
$$

Nëse mungojnë të dy rreshtat, `NoReceipt` përshkruan regjistrin në atë çast. Arsyeja historike e refuzimit lexohet te gjurma e ekzekutimit. Kur mungon njëra anë ose faktet e efektit nuk përputhen me gjurmën e ruajtur, përgjigjja është `InconsistentEvidence`. Për një çift koherent të lidhur me një miratim tjetër me të njëjtin çelës përgjigjja është `KeyConflict`. Vendimi për një efekt historik përdor faktet historike edhe kur autoriteti është revokuar ndërkohë. [Testet e dëftesës](tests/receipt.rs)

Për thirrësin, mungesa e përgjigjes përputhet si me $E_k=0$ ashtu edhe me $E_k=1$. Testi nis dhe ndal një proces real në dy pika të kontrolluara, para dorëzimit dhe pas commit-it. Pas ndalimit, leximi në një lidhje të re jep përkatësisht `NoReceipt` dhe `Confirmed`. Kjo mat ndalimin e procesit në Windows. Humbja fizike e energjisë dhe konfirmimi nga një sistem tjetër kontabël mbeten jashtë provës. [Testi i ndërprerjes](tests/interrupted_process.rs)

## 4. Si u kontrollua rendi i ngjarjeve

Modeli përdor pesë ngjarje të dallueshme: revokimin $R$, ndryshimin e faturës $M$, dy dorëzime të të njëjtit miratim $A,B$ dhe leximin $Q$. Për gjendjen fillestare të vlefshme, $t_X$ është pozicioni i ngjarjes $X$. Parashikimi për ekzistencën e një efekti pas hapit $t$ është

$$
E_k(t)=\mathbf{1}\left[\min(t_A,t_B)\le t\ \land\ \min(t_A,t_B)<\min(t_R,t_M)\right].
$$

Dy flamuj tregojnë nëse përgjigjja e secilit dorëzim humbet pas një commit-i të ri. Ata japin katër kombinime. Programi provon çdo renditje mbi një regjistër SQLite të ri në memorie. Pas çdo hapi krahason parashikimin e pavarur me rezultatin e pronarit, dy numërimet, shumën, revizionin, epokën dhe lejen. Gjithsej janë $5!\times2^2=480$ histori dhe $480\times5=2\,400$ hapa. Në 240 histori pati një efekt dhe në 240 pati zero. Ky numërim është shterues për këto pesë ngjarje të modelit. Testet në disk dhe 32 lidhjet konkurruese matin sjellje plotësuese. [Modeli i ekzekutueshëm](examples/check_model.rs) · [Rezultati i matur](evidence/model.json)

Riluajtja merr nga `capture.json` miratimin origjinal, gjendjen fillestare, ndryshimet e renditura, mënyrën e dorëzimit dhe vëzhgimet. Në një dosje të re ajo verifikon sërish nënshkrimin dhe krahason gjendjen pas çdo hapi. Nënshkrimi mbulon miratimin. Përputhja e gjurmës tregon riprodhueshmëri nën këto hyrje. Çelësi demonstrues është publik dhe vetë kapja nuk ka dëshmues të jashtëm. [Riluajtja](src/replay.rs) · [Kapja e përfshirë](evidence/fixture/capture.json)

## Burimet e referencës

[Mark Kerchenski](https://www.linkedin.com/in/ACoAAFLihdIB8vcdNKq4JzSxsCEMy2ubKnENbMk) është autori i skenarit sipas atribimit të konfirmuar nga Bledar Gjata. Kopja e dhënë e PDF-së nuk përmban emër autori. Dokumenti *Edge Case – Stale-State Execution After Approval*, SHA-256 `34a6b89be51a4bf0dc33a8db93ba4a2cf40119601ff92e0700c939030fa24842`, përcakton T+00–T+06. T+06 është kushtor. Prandaj kontrolli me revokim dhe prova e humbjes pas commit-it nisen nga dy kopje të pavarura të faturës.

Në ESS-MAI, `shadow/src/shadow_gateway.rs::commit_decision` dhe matrica lokale `PHASE_012_REPLAY_IDEMPOTENCY_MATRIX.md` shërbejnë si referenca për pronësinë e vendimit, identitetin dhe rileximin e dëftesës. Në `codex_zvn`, `runtime/shadow/src/process_bridge.rs` kontrollon evidencën ekzistuese dhe `runtime/shadow-contracts/src/negative_asset.rs` dallon dështimin e procesit nga kundërprova ndaj një pohimi. Për faturën, mungesa e përgjigjes është një fakt për komunikimin. Dëftesa jep evidencën e veçantë për efektin. Formalizimi dhe eksperimentet e këtij dokumenti janë të PoC012.
