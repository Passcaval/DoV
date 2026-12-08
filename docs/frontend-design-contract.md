# DocVault Frontend Design Direction & Evidence Contract

Governed by `.agents/skills/frontend-design-direction/SKILL.md` (`affaan-m/ECC`).

## 1. Design Direction

1. **Purpose:** Self-hosted, password-gated universal document and image repository with hierarchical categorization, multi-dimensional tagging, inline multi-format preview, and AI-assisted hybrid/RAG retrieval.
2. **Audience:** Individual owner / technical user who repeatedly uploads arbitrary files, organizes them into nested folders and tags, previews/downloads assets, and searches by keyword or natural language. First scan priority: left category tree + top search bar + scannable file list/gallery + immediate upload action.
3. **Tone:** Utilitarian, calm, archival-technical, refined — engineered for repeated daily operation with crisp hierarchy, high contrast, and zero marketing fluff.
4. **Memorable Detail:** **Split-Archive Workbench with Inline Citation Inspector & Drag-to-File Categorization** — clicking any document row or AI citation card opens a structured inspection rail (live preview, SHA-256 fingerprint, AI index state, editable category/tags/notes), and dragging documents onto sidebar category nodes re-files them immediately.
5. **Constraints:** React 19 + TypeScript + Vite + Tailwind CSS v4 static SPA served by Rust Axum; target viewports `1440x900` (desktop) and `390x844` (mobile); multi-dimensional restrained palette (neutral stone `#F6F7F8` / `#FFFFFF`, deep ink `#181A1F`, muted slate `#5A6270`, cobalt primary `#1B5FD9`, amber processing `#B4690E`, sage ready `#1A7F5A`, rust destructive `#C23B3B`); keyboard accessible; `prefers-reduced-motion` compliant; zero cards-inside-cards, zero purple gradients, zero emojis.

## 2. Target Viewports
- `1440x900` — Desktop three-pane workbench (256px sidebar, fluid document canvas, 440px preview/inspector drawer)
- `390x844` — Mobile single-column layout (slide-over navigation drawer, full-width search & list/gallery, full-sheet preview modal, >= 44px touch targets)

## 3. Content States Contract

| State | Trigger | Visible Feedback | Safe Next Action |
| --- | --- | --- | --- |
| `loading` | Initial auth check, document list fetch, search query, or upload in progress | Dimension-matched skeleton rows/tiles and bottom-right upload progress strip without layout shift | Cancel upload or switch category/view |
| `empty` | Fresh vault with 0 documents, empty category, or search returning 0 hits | Clear explanation of why the view is empty + subtle line icon | Primary button to upload files or reset active search/category filters |
| `error` | Network failure, wrong password, rate limit (`429`), upload rejection, or AI API error | Inline contextual alert banner with exact server error message | Retry action, adjust AI settings, or wait for lockout cooldown |
| `partial` | Document uploaded successfully while AI indexing is still `queued`/`processing` or AI API is unconfigured (`keyword_only`) | Document remains immediately browsable/downloadable while showing a distinct `索引中` / `仅关键词` status indicator | Download/preview file immediately, configure AI API in Settings, or click manual Re-index |
| `success` | Upload completed, metadata saved, category moved, password updated, or AI connectivity test passed | Non-blocking toast confirmation and immediate state reflection in the list/tree | Open uploaded document, undo filter, or continue browsing |
| `permission` | Unauthenticated visit, expired session (`401`), or manual Lock action | Full-viewport Vault Lock / First-Time Setup screen blocking all repository data and file endpoints | Enter vault password to unlock (or complete one-time password setup) |
