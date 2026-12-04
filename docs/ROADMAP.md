# CuciCode roadmap

Plan scris la 2026-12-04; starea, măsurătorile și etapa următoare sunt mai jos. Sursele: `TODO.md` (1–16), discuția despre Rust/GPUI și analiza proiectelor de referință (Orchestrator, nexttech-toolkit, ArtCraft, OpenIDEA, Discord Phoenix).

## Stare (v0.2.2)

| Fază | Stare | Unde |
|---|---|---|
| 0 – punctul 12 | gata | PR #1 |
| 1 – paritate cu Orchestrator | gata | PR #2 |
| 2 – UX și cost | gata | PR #3–#6, #12 |
| 3 – pluginul CuciCode pe contractul nexttech | parțial: dispecer, memorie, scope la onboarding, cost per chat și plafon de tool-uri sunt gata; pluginul `cucicode` nu are `orchestration.json` și `pipelines/*.yaml` (3.1), pipeline-ul propriu a rămas fallback (ADR 31) | PR #7–#10, #13 |
| 4 – add-on-uri | gata, cu limitele din ADR 43 | PR #11, #22 |
| 5 – nucleul Rust | **doar început**: crate-urile `core`, `orchestration`, `agent`, tipuri generate; sesiunile și pipeline-urile rulează tot în sidecar-ul Node; `crates/agent` e un trial nefolosit de aplicație; `protocol` și `trackers` nu există | PR #14, #15, #17, #18, #20; ADR 37–41 |
| 6 – Rust Mode | gata, fără skill-ul gpui și fără `ship-rust` (ADR 39) | PR #16 |
| 7 – GPUI | **CuciCode Native** pe ramura `gpui`: proiecte, sesiuni, chat, permisiuni, întrebări, model, context și cost, peste motorul Rust; release-uri `native-v*` pre-release | PR #19, PR-ul ramurii `feature/native-client`; ADR 42, 47 |
| – pluginul împărțit în `cucicode-extras` și `cucicode` | gata | PR #24, #25; ADR 44 |

## Ramuri și release-uri (din 2026-12-04)

- `main` nu se mai modifică.
- `tauri`: aplicația de azi (Tauri + React). Release-uri `v*`, pe care le urmează updater-ul.
- `gpui`: aplicația nativă, 100% Rust, ca experiment. Release-uri `native-v*`, marcate pre-release, ca updater-ul aplicației Tauri să nu le ia drept „latest”. Se instalează alături de cea Tauri.
- Fiecare schimbare: branch propriu, PR în `tauri` sau `gpui`. `gpui` preia periodic din `tauri` crate-urile comune.

## Măsurat: de unde vine încetineala (2026-12-04)

Mesajul „Reply with ok” pe Haiku, în acest repo, Claude Code 2.1.336:

| Caz | `init` | primul token | rezultat |
|---|---|---|---|
| prin Agent SDK (Node), pornire la rece | 4,4–5,5 s | 5,2–6,2 s | 7,0–7,9 s |
| CLI `claude` direct (cum îl pornește Rust), la rece | 3,9–6,6 s | 4,7–7,2 s | 5,8–8,5 s |
| CLI la rece, fără pluginuri și MCP | 2,5 s | 3,3 s | 4,4 s |
| CLI pornit cu 10 s înainte de mesaj | 0,9 s | 1,6–2,2 s | 2,8–3,5 s |

CuciCode Native (release, Intel Iris Xe): fereastra apare în 1,2 s; după deschiderea chatului proiectului, aplicația ocupă 93 MB (73 MB privat), plus procesul `claude` (~220 MB, același la ambele aplicații). Primul cadru cu 5.000 de rânduri e sub 2 s (testul din `apps/native/tests/chat.rs`). Comparația cu aplicația Tauri (WebView2 + Node) e de făcut pe build-uri release.

Concluzii:
- Sidecar-ul Node nu e cauza principală: SDK-ul și CLI-ul direct au aceleași timpi. Node costă ~70 MB RAM și un proces în plus.
- Costul mare e pornirea CLI-ului pentru fiecare chat, iar pluginurile și serverele MCP adaugă ~5 s.
- Pornirea sesiunii din timp (pre-warm) ascunde aproape tot: primul token vine în ~2 s în loc de ~8 s.

## Etapa următoare: motorul Rust și aplicația GPUI

1. **Pre-warm în aplicația Tauri** (`tauri`, S). Sesiunea se deschide când alegi proiectul sau după o repornire, nu la primul mesaj. Cel mai mare câștig, independent de Node sau Rust.
2. **Motorul de sesiuni în Rust** (`tauri`, L). `crates/agent` primește ce folosește sidecar-ul pentru chat:
   - opțiunile de pornire (setări, pluginuri, env, `--replay-user-messages`, file checkpointing);
   - normalizarea mesajelor în evenimentele din `packages/protocol`, aceleași pe care le afișează UI-ul;
   - permisiunile și AskUserQuestion prin `can_use_tool`;
   - control: interrupt, model, permission mode, info, output style, MCP per chat, rewind;
   - lista de sesiuni din `~/.claude/projects`.

   Setarea „Agent engine: Node SDK / Rust (beta)” alege motorul pentru chat. Pipeline-urile rămân în sidecar-ul Node, pornit doar când e nevoie de ele, până la portarea motorului de pipeline în `crates/orchestration` (pasul 4).
3. **Aplicația GPUI** (`gpui`, L). Nu e o copie a aplicației Tauri, ci un client nativ concentrat pe ce se folosește zilnic și pe senzația de fluiditate:
   - proiecte și sesiuni, cu pre-warm;
   - chat cu streaming, Markdown și cod, timeline-ul de tool-uri și subagenți pliabil;
   - permisiuni și întrebări inline, model, effort și mod de permisiuni;
   - context și cost pe chat;
   - totul peste `crates/agent` și `crates/core`, fără Node și fără webview.

   Se măsoară față de Tauri: memorie, pornire, cadre pe secundă la 5.000 de mesaje.
4. **Pipeline-urile în Rust** (`tauri`, apoi `gpui`, XL). Motorul din `sidecar/src/orchestration` se portează în `crates/orchestration`, plus `crates/trackers` (Linear, Kaneo, Bitbucket). Abia după asta Node nu mai e necesar deloc.

## Reguli de cost (se aplică la tot ce urmează)

- **Nimic „always-on” fără măsurare.** Orice skill, plugin, MCP sau hook nou are costul fix pe tură măsurat înainte să fie pornit implicit (faza 3.6).
- **Sesiunile de pipeline rămân lean.** Încarcă doar pluginul echipei. Add-on-urile instalate la nivel de user nu ajung în ele, pentru că nu se încarcă setările user (`settingSources: project, local`).
- **Cel mult un skill de stil activ** (caveman *sau* i-have-adhd), peste stilul Concise.
- **Un singur set de agenți per proiect:** nexttech-toolkit pentru proiectele de muncă, cucicode pentru cele personale. Nu se încarcă amândouă.
- **Ce poate face codul nu face modelul.** Scanări de foldere, git, API Bitbucket/Linear/Kaneo, clasificări simple: scripturi, nu apeluri de model (regula din Orchestrator).

## Faza 0 – închiderea punctului 12 (S)

- PR pentru `chore/nexttech-toolkit-integration` și test manual în aplicație: Onboard, apoi un pipeline mic.
- `.openidea/` (lăsat de OpenIDEA în repo) intră în `.gitignore`.

## Faza 1 – paritate cu Orchestrator: munca de zi cu zi (L)

1. **Actualizarea pluginului 0.4.0 → 0.12.2.** Versiunea instalată e mult în urma repo-ului. Diferențele de contract trebuie preluate: `when` pe setări (de exemplu Tracker), scripturile `tasks`, `prs`, `mockups`, cheile Kaneo. Fără asta, 1.3–1.5 nu au date.
2. **Rulare = chat nou (TODO 14).** O rulare pornită din buton, din Tasks sau din onboarding deschide un chat numit după ea („NEX-142 · Ship a ticket”). Rularea propusă de agent rămâne în conversația ei. Chat-ul are două tool-uri:
   - `pipeline_status`: nu cere aprobare.
   - `resume_pipeline`: cere aprobare și primește instrucțiuni pentru următorul pas.
3. **Istoricul pipeline-urilor (TODO 14).** Panoul Pipelines din drawer-ul proiectului:
   - Rulările active primele, apoi restul, de la cea mai nouă.
   - Pentru fiecare: bara de stagii, branch, durată, „Open chat”, Stop/Resume.
   - `RunStore` devine global, cu ultimele 300 de rulări, ca în Orchestrator; azi păstrează 30 pe proiect.
4. **Bitbucket și Kaneo (TODO 15).**
   - **Tracker:** Linear sau Kaneo, ales per proiect. Kaneo are workspace și proiect, iar agenții îl folosesc prin `@kaneo/mcp`.
   - **Panoul Tasks:** filtre Mine/All, căutare și „Run”, care deschide `bugfix` sau `ship-ticket` cu tichetul completat.
   - **Mutarea tichetelor:** pipeline-ul le mută doar înainte pe board.
   - **Chip-uri de repo** în header: branch, modificări necomise, `PR #n` (link Bitbucket), conturul activ cât timp rulează un pipeline.
   - **Review PR:** findings-urile vin ca carduri bifabile. „Add N comments in Bitbucket” le postează sub contul tău, „Don't post” nu postează nimic.
   - **Fix PR comments.**
   - **Mockups:** ultimul din fază, opțional.
5. **Proiect părinte cu mai multe repo-uri (TODO 16).**
   - **Setări → Repos:** lista subfolderelor, cu și fără git. Cele fără git apar marcate „no git”.
   - **Pentru fiecare repo:** base, branch-uri protejate și componente, citite din `repo.json`.
   - **Acțiuni:** „Remove” și „Add repo”. Alegerea se salvează local, nu în repo, și decide ce primesc `ORCH_REPOS`, onboarding-ul, chip-urile și CodeGraph (de exemplu, doar `tech-community-service` și `tech-community-ui`).
6. **Command palette (Ctrl+K)** cu toate comenzile pluginului și ale aplicației.

## Faza 2 – UX și cost, câștiguri rapide (M)

Fiecare punct e independent.

- **TODO 6:** blocuri de cod cu highlight, eticheta limbajului și Copy, inclusiv în chat-urile subagenților.
- **TODO 13:** `@` deschide un selector de fișiere (fuzzy, din proiect, cu repo-urile alese la 1.5). Fișierele alese apar ca chip-uri.
- **TODO 11:** AskUserQuestion ca formular.
  - Fiecare întrebare are opțiunile ei (radio sau checkbox, după `multiSelect`) și propriul câmp „Alt răspuns”.
  - Răspunsul pleacă structurat, legat de întrebare.
- **TODO 4:** tab-ul Usage Tips și butonul din Projects. Sfaturile sunt legate de date reale, de exemplu „chat-ul ăsta re-trimite acum N tokeni pe tură”.
- **TODO 7:** zoom global (Ctrl +/−/0) și secțiuni redimensionabile sau ascunse, cu starea memorată.
- **TODO 2:** widget-ul de context arată și pentru subagenți: tokeni, cache, cost.

## Faza 3 – pluginul CuciCode pe contractul nexttech (L)

1. **`plugin/cucicode` primește `orchestration.json` și `pipelines/*.yaml`.**
   - `feature`: planner → story-writer → worker → tester → reviewers, cu gate pe plan.
   - Plus `fix`, `review`, `onboard`, `small-change`.
   - Pipeline-ul de story scris special în CuciCode se șterge, ca să rămână un singur motor.
2. **Dispecerul (TODO 9 și 10).**
   - Un hook `UserPromptSubmit` rulează întâi un script determinist. Clasificarea pe Haiku vine doar când scriptul nu poate decide.
   - **Întrebare:** răspunde în chat.
   - **Modificare minusculă:** ≤3 linii, un fișier, fără comportament, interfață, schemă sau config nou. Se editează direct, apoi rulează verificările.
   - **Altfel:** propune pipeline-ul.
   - „Niciodată pe main” e impus de un hook. Utilizatorul poate forța o cale, cu excepția acestei reguli.
3. **Politica de tool-uri (TODO 5, de discutat).** Propunerea:
   - Cunoștințele generale primesc răspuns fără tool-uri.
   - Căutarea în cod se face prin CodeGraph, 1–2 apeluri.
   - Se citesc doar fișierele care se modifică.
   - Output-ul lung (teste, loguri) merge la agenți Haiku care întorc un rezumat.
   - Un plafon de apeluri pe tură e verificat de un hook.
4. **Onboarding (TODO 8).** Un pas `ask` întreabă: tot codul sau doar anumite module/repo-uri? Lista de module vine din 1.5.
5. **Memorie (TODO 1).**
   - Settings → Memory afișează și editează memoria pe care Claude Code o ține deja per proiect (`~/.claude/projects/<proiect>/memory`), plus `CLAUDE.md` și `.claude/rules`.
   - Pentru fiecare se vede câți tokeni injectează în fiecare sesiune.
   - Fără un sistem de memorie suplimentar (vezi „Ce nu intră”).
6. **Tool-uri la cerere (TODO 3).**
   - CuciCode măsoară singur costul fix pe tură (system prompt, definițiile MCP, descrierile de skill-uri) din usage-ul primei ture și îl arată per chat.
   - MCP-urile se pornesc per chat sau per pas de pipeline, nu global.
   - Context-tax rămâne doar ca referință, nu se instalează.

## Faza 4 – manager de add-on-uri (M)

- **Catalog în Settings → Add-ons:** instalare prin `claude plugin marketplace add` și `claude plugin install`, la o versiune fixată, după confirmarea ta (e cod de la terți).
- **Switch on/off:** modifică `enabledPlugins`.
- **Profiluri:** „Economic” sau „Normal”.

| Add-on | Verdict | Motiv |
|---|---|---|
| ponytail (DietrichGebert) | Da, oprit implicit, test A/B | Promite mai puțin cod per schimbare. Are hook-uri Node, deci are nevoie de `node` pe PATH (aceeași rezolvare ca pentru codegraph). |
| caveman (JuliusBrussee) | Da, alternativă la i-have-adhd | Mai puțini tokeni de output. `compress` pe `CLAUDE.md` scade și input-ul. |
| i-have-adhd (ayghri) | Da, alternativă la caveman | Doar 10 reguli, foarte ieftin. Se suprapune cu Concise, deci se pornește doar unul. |
| napkin (blader) | **Nu** | Skill mereu activ care citește integral, în fiecare sesiune, un fișier care tot crește. Dublează memoria nativă a Claude Code. Ideea bună (lecțiile din greșeli) e preluată în 3.5. |
| claude-mem (thedotmack) | **Nu** | Hook-uri pe fiecare apel de tool și un al doilea model care ia notițe, plătit separat de planul tău. Vine cu Bun, uv și Chroma, telemetrie pornită implicit și un trial care cere card. Codul firmei ar ajunge la acel model. |
| Din awesomeclaude.ai | Nimic instalat | CodeGraph acoperă deja cxpak, Serena și CodeGraphContext. Status line-urile dublează widget-ul de context. Chisle se suprapune cu ponytail. context-mode se evaluează doar dacă măsurătorile din 3.6 arată că output-ul MCP e costul mare. |

## Faza 5 – nucleul Rust, după modelul Phoenix (XL)

- **Workspace Cargo `crates/`.**
  - Un crate per domeniu: `core` (proiecte, setări, git), `orchestration` (motorul de pipeline portat din `sidecar/src/orchestration`), `protocol`, `agent`, `trackers` (Linear, Kaneo, Bitbucket).
  - `src-tauri` rămâne doar lipici: comenzi și evenimente.
- **Tipuri generate.** IPC-ul tipat se generează cu tauri-specta în `bindings.ts`, ca în OpenIDEA. Dispar tipurile duplicate în zod.
- **Fără Node.** Rust pornește direct CLI-ul `claude` cu `stream-json`.
  - Aprobările trec prin `--permission-prompt-tool`.
  - `run_pipeline`, `pipeline_status` și `resume_pipeline` devin un server MCP în Rust (rmcp).
  - Întâi un spike. Dacă nu merge, sidecar-ul Node rămâne doar pentru sesiunile de agent.
- **Practici preluate:**
  - **ArtCraft:**
    - `unsafe` interzis și lint-uri clippy pe deny, fără `allow`.
    - `thiserror` în biblioteci, `anyhow` în aplicație.
    - `log` în loc de `println`.
    - Teste în `tests/it/main.rs`.
    - Un `AGENTS.md` comun, cu `CLAUDE.md` care conține doar `@AGENTS.md`.
  - **OpenIDEA:**
    - Fiecare comandă IPC întoarce un `Result` tipat.
    - Feature-urile din UI nu se importă între ele.
    - Fiecare acțiune are un id stabil, cu keymap și condiții „when”, folosite de command palette.

## Faza 6 – Rust Mode (M)

Un profil care se activează automat când proiectul are `Cargo.toml`, sau manual:
- Un agent `rust-dev` și skill-ul gpui al `gpui-component`, încărcat doar în proiecte GPUI.
- `cargo check`, `clippy` și `test` rulate prin test-runner (pe Haiku, întoarce un rezumat).
- Un pipeline `ship-rust`.

„GOD mode” = planner pe Opus, lint-uri stricte și gate pe fiecare pas. Așa e mai scump, deci se pornește explicit. Primul proiect pe care îl folosim e chiar CuciCode (fazele 5 și 7).

## Faza 7 – interfața GPUI, experiment (XL)

- **Spike pe Windows întâi:**
  - Un chat cu 5.000 de mesaje, cu markdown și highlight.
  - Input cu diacritice/IME.
  - Dialoguri de fișiere.
  - Terminal prin `alacritty_terminal`, ca în Zed.
- **Riscuri:** GPUI se ia direct din repo-ul Zed, versiunea de pe crates.io e veche, iar Windows e platforma cel mai puțin testată.
- **Dacă trece:** `apps/native` peste `crates/`, ecran cu ecran (chat, proiecte, setări), în spatele opțiunii „UI nativ (beta)”.
- **Tauri rămâne interfața implicită.**
  - ArtCraft și OpenIDEA, ambele aplicații Rust mari, livrează tot pe Tauri.
  - Câștigul de tip Phoenix vine în mare parte din nucleul Rust (faza 5). UI-ul nativ e un pas în plus.

## Ce nu intră și de ce

- **napkin și claude-mem:** vezi tabelul din faza 4.
- **Liste „awesome” de agenți și persona:** neverificate, adaugă context la fiecare tură.
- **Pluginuri WASM, ca în OpenIDEA:** contractul `orchestration.json` ajunge pentru ce ai nevoie.

## TODO → fază

| TODO | Fază | TODO | Fază |
|---|---|---|---|
| 1 memorie | 3.5 | 9 dispecer | 3.2 |
| 2 context subagenți | 2 | 10 schimbări mici | 3.2 |
| 3 tool-uri la cerere | 3.6 | 11 Q&A | 2 |
| 4 Usage Tips | 2 | 12 nexttech | 0 (gata) |
| 5 politica de tool-uri | 3.3 (de discutat) | 13 `@` fișiere | 2 |
| 6 blocuri de cod | 2 | 14 chat per rulare și istoric | 1.2, 1.3 |
| 7 zoom și secțiuni | 2 | 15 Bitbucket și Kaneo | 1.1, 1.4 |
| 8 scope la onboarding | 3.4 | 16 repo-uri în folderul părinte | 1.5 |
