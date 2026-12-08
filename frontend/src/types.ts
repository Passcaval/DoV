export interface AuthStatus {
  initialized: boolean;
  authenticated: boolean;
}

export interface SessionInfo {
  id: string;
  ip_address: string | null;
  user_agent: string | null;
  expires_at: string;
  created_at: string;
  is_current: boolean;
}

export interface CategoryItem {
  id: string;
  parent_id: string | null;
  name: string;
  icon: string;
  color: string;
  sort_order: number;
  is_builtin: boolean;
  system_key: string | null;
  document_count: number;
  created_at: string;
}

export interface CategoryNode extends CategoryItem {
  children: CategoryNode[];
  depth: number;
  total_count: number;
}

export interface TagItem {
  id: string;
  name: string;
  color: string;
  document_count: number;
  created_at: string;
}

export interface TagBrief {
  id: string;
  name: string;
  color: string;
}

export type FileKind =
  | "image"
  | "document"
  | "spreadsheet"
  | "presentation"
  | "text"
  | "audio"
  | "video"
  | "archive"
  | "other";

export type IndexStatus = "pending" | "processing" | "ready" | "keyword_only" | "failed";

export interface DocumentItem {
  id: string;
  category_id: string | null;
  category_name: string | null;
  blob_sha256: string;
  title: string;
  original_filename: string;
  extension: string;
  mime_type: string;
  file_kind: FileKind;
  file_size: number;
  has_thumbnail: boolean;
  description: string;
  ai_summary: string;
  index_status: IndexStatus;
  index_error: string | null;
  tags: TagBrief[];
  created_at: string;
  updated_at: string;
}

export interface DocumentDetail extends DocumentItem {
  extracted_text_preview: string;
  chunk_count: number;
  metadata: Record<string, unknown>;
}

export interface DocumentListResponse {
  items: DocumentItem[];
  total: number;
  page: number;
  page_size: number;
}

export interface SearchHit {
  id: string;
  category_id: string | null;
  category_name: string | null;
  title: string;
  original_filename: string;
  extension: string;
  mime_type: string;
  file_kind: FileKind;
  file_size: number;
  has_thumbnail: boolean;
  ai_summary: string;
  index_status: IndexStatus;
  snippet: string;
  score: number;
  match_type: "hybrid" | "keyword" | "semantic";
  tags: TagBrief[];
  created_at: string;
}

export interface SearchResponse {
  query: string;
  effective_mode: string;
  total: number;
  page: number;
  page_size: number;
  hits: SearchHit[];
}

export interface RagSource {
  index: number;
  document_id: string;
  title: string;
  file_kind: FileKind;
  category_name: string | null;
  snippet: string;
}

export interface AiSettingsView {
  base_url: string;
  has_api_key: boolean;
  api_key_masked: string;
  chat_model: string;
  embedding_model: string;
  vision_model: string;
  enable_vision: boolean;
  enable_auto_summary: boolean;
}

export interface TestAiResponse {
  chat_ok: boolean;
  chat_message: string;
  embedding_ok: boolean;
  embedding_dim: number | null;
  embedding_message: string;
}

export interface AiSuggestResponse {
  summary: string;
  suggested_category: string | null;
  suggested_tags: string[];
}

export interface VaultStats {
  total_documents: number;
  total_bytes: number;
  unique_blob_bytes: number;
  total_categories: number;
  total_tags: number;
  indexed_ready: number;
  indexed_pending: number;
  indexed_keyword_only: number;
  indexed_failed: number;
  queued_jobs: number;
  ai_configured: boolean;
}
