# ADR-0024: Vector memory in sqlite-vec; provider embeddings first

- Status: Accepted. Spike S4; the owner chose both on 2026-11-30 (plan §8 questions 4 and 7)
- Date: 2026-11-30
- Refs: `technical_prd.md` §6; QA plan §2 (vector top-10 ≤ 18 ms on 50k lines, installer ≤ 18 MB, daemon idle ≤ 22 MB); plan P4.1; `docs/spikes.md` §S4

## Context

The code index (plan P4.1) needs a vector store and an embedding model. The tech PRD names LanceDB and a local model. The QA table caps the installer at 18 MB and the daemon's idle memory at 22 MB.

## Decision

- **Store: `sqlite-vec`, replacing LanceDB.** Each workspace keeps its code index in `<workspace>/.virtual-office/index.db`: chunk rows plus a `vec0` table. It uses the same bundled SQLite and extension as `office.db`, so no second storage engine, file format or toolchain. Deleting the folder still only costs a re-index (ADR-0019).
- **Embeddings, in this order:**
  1. An embeddings endpoint the user has configured: any OpenAI-compatible `/v1/embeddings`, such as OpenAI, or Ollama on the user's machine. Some providers, Anthropic among them, have none.
  2. The local model (bge-small-en-v1.5, downloaded on first use), when the user turns it on. It runs in a short-lived `office-indexer` helper process that the daemon starts for an indexing pass and that exits afterwards. The model is never loaded into the daemon.
  3. Neither: `code_search` uses tree-sitter symbols and text search only, and the Library's code-index card says embeddings are off.
- **Large repositories.** Past about 10,000 chunks, use binary quantization (`bit[384]`) for a first pass, then re-rank the top hits exactly (to measure in P4.1).

## Evidence (S4, Windows 11, SSD, 384 dimensions, cosine, exact top-10)

| | Result |
|---|---|
| sqlite-vec size | +0.20 MB raw, +0.07 MB compressed on top of SQLite |
| 2,500 vectors (≈ a 50k-line repository) | **3.7 ms p50, 5.4 ms p95** |
| 10,000 / 50,000 vectors | 12.9 / 74 ms p50 |
| Memory | The whole process stays at 8.4 MB working set |
| candle BERT (bge-small shape) | +4.5 MB binary; 318 MB private while loaded, 200 MB still held after dropping it; about 140 ms per 256-token chunk |
| LanceDB 0.41 | Not built here: it needs `protoc`, and building that from source failed under MinGW. Its dependency tree has 427 crates against 13 for the sqlite-vec spike |

## Consequences

- The installer and the daemon's idle memory are unaffected by the vector store.
- An indexing pass with local embeddings is heavy and slow on a laptop CPU (about 6 minutes for 2,500 chunks here), which is another reason it runs in its own process at low priority.
- fastembed / ONNX Runtime was not measured: its build downloads a prebuilt native library from outside crates.io. If local embeddings become the default, measure it against candle first.
- Plan P4.1 uses sqlite-vec in `<workspace>/.virtual-office/index.db` instead of LanceDB in `.virtual-office/lancedb/`. The tech PRD (§6.2) and the QA plan still say LanceDB; this record and plan D21 take precedence.
- Each chunk row stores which embedding model produced it. A change of model re-embeds the index; mixed vectors are never compared.
