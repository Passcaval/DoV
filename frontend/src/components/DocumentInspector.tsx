import { useEffect, useState } from "react";
import {
  Check,
  Download,
  ExternalLink,
  Maximize2,
  Plus,
  RefreshCw,
  Save,
  Sparkles,
  Tag,
  Trash2,
  X,
} from "lucide-react";
import { api } from "../api/client";
import type { AiSuggestResponse, DocumentDetail, TagItem } from "../types";
import { cn, fileKindLabel, formatBytes, formatDateTime, indexStatusInfo } from "../lib/format";
import { FileTypeIcon } from "./FileTypeIcon";

interface DocumentInspectorProps {
  documentId: string | null;
  allTags: TagItem[];
  onClose: () => void;
  onUpdated: () => void;
  onDeleted: (id: string) => void;
  onCreateTag: (name: string) => Promise<TagItem>;
  onNotify: (msg: string, tone?: "success" | "error") => void;
}

export function DocumentInspector({
  documentId,
  allTags,
  onClose,
  onUpdated,
  onDeleted,
  onCreateTag,
  onNotify,
}: DocumentInspectorProps) {
  const [detail, setDetail] = useState<DocumentDetail | null>(null);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const [title, setTitle] = useState("");
  const [description, setDescription] = useState("");
  const [aiSummary, setAiSummary] = useState("");
  const [selectedTagIds, setSelectedTagIds] = useState<string[]>([]);
  const [newTagInput, setNewTagInput] = useState("");

  const [saving, setSaving] = useState(false);
  const [reindexing, setReindexing] = useState(false);
  const [suggesting, setSuggesting] = useState(false);
  const [suggestion, setSuggestion] = useState<AiSuggestResponse | null>(null);
  const [lightboxOpen, setLightboxOpen] = useState(false);
  const [textContent, setTextContent] = useState<string | null>(null);

  useEffect(() => {
    if (!documentId) {
      setDetail(null);
      return;
    }
    let cancelled = false;
    setLoading(true);
    setError(null);
    setSuggestion(null);
    setTextContent(null);

    api
      .getDocument(documentId)
      .then((d) => {
        if (cancelled) return;
        setDetail(d);
        setTitle(d.title);
        setDescription(d.description);
        setAiSummary(d.ai_summary);
        setSelectedTagIds(d.tags.map((t) => t.id));

        if (d.file_kind === "text" && d.file_size <= 256 * 1024) {
          fetch(`/api/documents/${d.id}/content`, { credentials: "same-origin" })
            .then((r) => (r.ok ? r.text() : null))
            .then((txt) => {
              if (!cancelled && txt !== null) setTextContent(txt);
            })
            .catch(() => {});
        }
      })
      .catch((err) => {
        if (!cancelled) setError(err instanceof Error ? err.message : "加载文档详情失败");
      })
      .finally(() => {
        if (!cancelled) setLoading(false);
      });

    return () => {
      cancelled = true;
    };
  }, [documentId]);

  if (!documentId) return null;

  const handleSave = async () => {
    if (!detail) return;
    setSaving(true);
    try {
      const updated = await api.updateDocument(detail.id, {
        title: title.trim() || detail.original_filename,
        description,
        ai_summary: aiSummary,
        tag_ids: selectedTagIds,
      });
      setDetail(updated);
      onUpdated();
      onNotify("文档属性已保存并触发索引更新", "success");
    } catch (err) {
      onNotify(err instanceof Error ? err.message : "保存失败", "error");
    } finally {
      setSaving(false);
    }
  };

  const handleReindex = async () => {
    if (!detail) return;
    setReindexing(true);
    try {
      await api.reindexDocument(detail.id);
      onUpdated();
      onNotify("已加入后台解析与向量化队列", "success");
      const refreshed = await api.getDocument(detail.id);
      setDetail(refreshed);
    } catch (err) {
      onNotify(err instanceof Error ? err.message : "重新索引失败", "error");
    } finally {
      setReindexing(false);
    }
  };

  const handleAiSuggest = async () => {
    if (!detail) return;
    setSuggesting(true);
    setSuggestion(null);
    try {
      const res = await api.aiSuggest(detail.id);
      setSuggestion(res);
    } catch (err) {
      onNotify(err instanceof Error ? err.message : "AI 建议生成失败", "error");
    } finally {
      setSuggesting(false);
    }
  };

  const applySuggestion = async () => {
    if (!suggestion) return;
    if (suggestion.summary) setAiSummary(suggestion.summary);
    const nextTagIds = new Set(selectedTagIds);
    for (const tagName of suggestion.suggested_tags) {
      const existing = allTags.find((t) => t.name.toLowerCase() === tagName.toLowerCase());
      if (existing) {
        nextTagIds.add(existing.id);
      } else {
        try {
          const created = await onCreateTag(tagName);
          nextTagIds.add(created.id);
        } catch {
          // ignore
        }
      }
    }
    setSelectedTagIds(Array.from(nextTagIds));
    setSuggestion(null);
    onNotify("已填入 AI 建议，点击「保存更改」生效", "success");
  };

  const handleQuickAddTag = async () => {
    const clean = newTagInput.trim().replace(/^#/, "");
    if (!clean) return;
    try {
      const tag = await onCreateTag(clean);
      if (!selectedTagIds.includes(tag.id)) {
        setSelectedTagIds((prev) => [...prev, tag.id]);
      }
      setNewTagInput("");
    } catch (err) {
      onNotify(err instanceof Error ? err.message : "创建标签失败", "error");
    }
  };

  const handleDelete = async () => {
    if (!detail) return;
    if (!window.confirm(`确定删除文档「${detail.title}」吗？此操作无法撤销。`)) return;
    try {
      await api.deleteDocument(detail.id);
      onDeleted(detail.id);
      onNotify("文档已删除", "success");
    } catch (err) {
      onNotify(err instanceof Error ? err.message : "删除失败", "error");
    }
  };

  const toggleTag = (id: string) => {
    setSelectedTagIds((prev) =>
      prev.includes(id) ? prev.filter((item) => item !== id) : [...prev, id],
    );
  };

  const renderPreview = (d: DocumentDetail) => {
    const contentUrl = `/api/documents/${d.id}/content`;
    if (d.file_kind === "image") {
      return (
        <div className="relative rounded-lg overflow-hidden border border-[var(--border-rule)] bg-[var(--bg-canvas)]">
          <img
            src={contentUrl}
            alt={d.title}
            className="w-full max-h-64 object-contain cursor-zoom-in"
            onClick={() => setLightboxOpen(true)}
          />
          <button
            type="button"
            onClick={() => setLightboxOpen(true)}
            className="absolute bottom-2 right-2 h-8 px-2.5 rounded-md bg-black/65 text-white text-xs flex items-center gap-1 hover:bg-black/80"
          >
            <Maximize2 className="h-3.5 w-3.5" />
            放大查看
          </button>
        </div>
      );
    }

    if (d.extension === "pdf" || d.mime_type === "application/pdf") {
      return (
        <div className="rounded-lg overflow-hidden border border-[var(--border-rule)] bg-[var(--bg-canvas)]">
          <iframe src={contentUrl} title={d.title} className="w-full h-72 bg-white" />
          <div className="flex justify-end px-3 py-1.5 border-t border-[var(--border-rule)] bg-[var(--bg-surface)]">
            <a
              href={contentUrl}
              target="_blank"
              rel="noreferrer"
              className="text-xs text-[var(--accent)] hover:underline inline-flex items-center gap-1"
            >
              <ExternalLink className="h-3.5 w-3.5" />
              新标签页全屏预览 PDF
            </a>
          </div>
        </div>
      );
    }

    if (d.file_kind === "video") {
      return (
        <video
          src={contentUrl}
          controls
          className="w-full max-h-64 rounded-lg border border-[var(--border-rule)] bg-black"
        />
      );
    }

    if (d.file_kind === "audio") {
      return (
        <div className="p-4 rounded-lg border border-[var(--border-rule)] bg-[var(--bg-canvas)]">
          <audio src={contentUrl} controls className="w-full" />
        </div>
      );
    }

    if (textContent !== null) {
      return (
        <pre className="max-h-64 overflow-auto rounded-lg border border-[var(--border-rule)] bg-[var(--bg-canvas)] p-3 text-xs font-mono text-[var(--text-primary)] whitespace-pre-wrap break-all">
          {textContent.slice(0, 6000)}
        </pre>
      );
    }

    // Universal fallback for Office, archives, PSD, CAD, arbitrary binary formats
    return (
      <div className="rounded-lg border border-[var(--border-rule)] bg-[var(--bg-canvas)] p-4">
        <div className="flex items-center gap-3">
          <div className="h-11 w-11 rounded-lg bg-[var(--bg-surface)] border border-[var(--border-rule)] flex items-center justify-center shrink-0">
            <FileTypeIcon kind={d.file_kind} className="h-5 w-5" />
          </div>
          <div className="min-w-0 flex-1">
            <div className="text-sm font-medium truncate">{d.original_filename}</div>
            <div className="text-xs text-[var(--text-secondary)] font-mono mt-0.5 truncate">
              {d.mime_type} · {formatBytes(d.file_size)}
            </div>
          </div>
        </div>
        {d.extracted_text_preview && (
          <div className="mt-3 pt-3 border-t border-[var(--border-rule)]">
            <div className="text-xs font-medium text-[var(--text-secondary)] mb-1">
              已提取文本预览（供 AI 检索）
            </div>
            <div className="max-h-36 overflow-auto text-xs text-[var(--text-primary)] leading-relaxed whitespace-pre-wrap">
              {d.extracted_text_preview.slice(0, 1200)}
            </div>
          </div>
        )}
      </div>
    );
  };

  return (
    <>
      <aside className="fixed inset-y-0 right-0 z-40 w-full sm:w-[440px] lg:static lg:z-auto lg:w-[430px] shrink-0 border-l border-[var(--border-rule)] bg-[var(--bg-surface)] flex flex-col h-[100dvh]">
        {/* Header */}
        <div className="h-14 px-4 border-b border-[var(--border-rule)] flex items-center justify-between gap-2 shrink-0">
          <div className="flex items-center gap-2 min-w-0">
            {detail && <FileTypeIcon kind={detail.file_kind} className="h-4 w-4 shrink-0" />}
            <span className="font-semibold text-sm truncate">
              {detail ? detail.title : "文档详情"}
            </span>
          </div>
          <div className="flex items-center gap-1 shrink-0">
            {detail && (
              <a
                href={`/api/documents/${detail.id}/download`}
                title="下载原文件"
                className="h-8 w-8 rounded-md flex items-center justify-center text-[var(--text-secondary)] hover:bg-[var(--bg-hover)] hover:text-[var(--text-primary)]"
              >
                <Download className="h-4 w-4" />
              </a>
            )}
            <button
              type="button"
              onClick={onClose}
              aria-label="关闭详情面板"
              className="h-8 w-8 rounded-md flex items-center justify-center text-[var(--text-secondary)] hover:bg-[var(--bg-hover)]"
            >
              <X className="h-4 w-4" />
            </button>
          </div>
        </div>

        {/* Body */}
        <div className="flex-1 overflow-y-auto p-4 space-y-5">
          {loading ? (
            <div className="space-y-4">
              <div className="h-48 rounded-lg skeleton-box" />
              <div className="h-8 rounded-md skeleton-box" />
              <div className="h-24 rounded-md skeleton-box" />
            </div>
          ) : error ? (
            <div className="rounded-lg border border-[var(--status-error)]/30 bg-[var(--status-error-bg)] p-3.5 text-sm text-[var(--status-error)]">
              {error}
            </div>
          ) : detail ? (
            <>
              {renderPreview(detail)}

              {/* Index status strip */}
              {(() => {
                const st = indexStatusInfo(detail.index_status);
                return (
                  <div className="flex items-center justify-between gap-2 py-2 px-3 rounded-lg bg-[var(--bg-canvas)] border border-[var(--border-rule)] text-xs">
                    <div className="flex items-center gap-2 min-w-0">
                      <span
                        className={cn(
                          "h-2 w-2 rounded-full shrink-0",
                          st.tone === "ready" && "bg-[var(--status-ready)]",
                          st.tone === "pending" && "bg-[var(--status-pending)]",
                          st.tone === "error" && "bg-[var(--status-error)]",
                        )}
                      />
                      <span className="font-medium">{st.label}</span>
                      <span className="text-[var(--text-tertiary)] tabular-nums">
                        · {detail.chunk_count} 个检索片段
                      </span>
                    </div>
                    <button
                      type="button"
                      disabled={reindexing}
                      onClick={handleReindex}
                      className="inline-flex items-center gap-1 text-[var(--accent)] hover:underline disabled:opacity-50 shrink-0 cursor-pointer"
                    >
                      <RefreshCw className={cn("h-3 w-3", reindexing && "animate-spin")} />
                      重新索引
                    </button>
                  </div>
                );
              })()}

              {detail.index_error && (
                <div className="text-xs rounded-lg bg-[var(--status-pending-bg)] text-[var(--status-pending)] px-3 py-2">
                  索引提示：{detail.index_error}
                </div>
              )}

              {/* Editable Metadata Form */}
              <div className="space-y-3.5">
                <div>
                  <label className="block text-xs font-medium text-[var(--text-secondary)] mb-1">
                    文档标题
                  </label>
                  <input
                    type="text"
                    value={title}
                    onChange={(e) => setTitle(e.target.value)}
                    className="w-full h-9 rounded-lg border border-[var(--border-strong)] bg-[var(--bg-surface)] px-3 text-sm"
                  />
                </div>

                <div className="flex items-center justify-between text-xs py-1.5 px-3 rounded-lg bg-[var(--bg-canvas)] border border-[var(--border-rule)]">
                  <span className="text-[var(--text-secondary)]">扩展名自动分类</span>
                  <span className="font-mono font-medium text-[var(--text-primary)]">
                    {detail.category_name || "其他"}
                  </span>
                </div>

                <div>
                  <div className="flex items-center justify-between mb-1">
                    <label className="text-xs font-medium text-[var(--text-secondary)]">
                      用户标签归类
                    </label>
                    <span className="text-xs text-[var(--text-tertiary)]">点击切换（如学习、娱乐）</span>
                  </div>
                  <div className="flex flex-wrap gap-1.5 mb-2">
                    {allTags.map((tag) => {
                      const active = selectedTagIds.includes(tag.id);
                      return (
                        <button
                          key={tag.id}
                          type="button"
                          onClick={() => toggleTag(tag.id)}
                          className={cn(
                            "h-7 px-2.5 rounded-md text-xs inline-flex items-center gap-1 border cursor-pointer",
                            active
                              ? "border-[var(--accent)] bg-[var(--accent-tint)] text-[var(--accent)] font-medium"
                              : "border-[var(--border-rule)] bg-[var(--bg-canvas)] text-[var(--text-secondary)] hover:border-[var(--border-strong)]",
                          )}
                        >
                          <Tag className="h-3 w-3" />
                          {tag.name}
                        </button>
                      );
                    })}
                  </div>
                  <div className="flex gap-1.5">
                    <input
                      type="text"
                      value={newTagInput}
                      onChange={(e) => setNewTagInput(e.target.value)}
                      onKeyDown={(e) => {
                        if (e.key === "Enter") {
                          e.preventDefault();
                          void handleQuickAddTag();
                        }
                      }}
                      placeholder="输入新标签名回车添加"
                      className="flex-1 h-8 rounded-md border border-[var(--border-rule)] bg-[var(--bg-surface)] px-2.5 text-xs"
                    />
                    <button
                      type="button"
                      onClick={handleQuickAddTag}
                      className="h-8 px-2.5 rounded-md border border-[var(--border-rule)] bg-[var(--bg-canvas)] hover:bg-[var(--bg-hover)] text-xs inline-flex items-center gap-1"
                    >
                      <Plus className="h-3.5 w-3.5" />
                      添加
                    </button>
                  </div>
                </div>

                <div>
                  <label className="block text-xs font-medium text-[var(--text-secondary)] mb-1">
                    手动备注（自动纳入 AI 检索）
                  </label>
                  <textarea
                    rows={3}
                    value={description}
                    onChange={(e) => setDescription(e.target.value)}
                    placeholder="对压缩包、设计源文件、图纸等无法直接解析正文的文件，补充备注即可被 AI 精准检索..."
                    className="w-full rounded-lg border border-[var(--border-strong)] bg-[var(--bg-surface)] px-3 py-2 text-sm resize-y"
                  />
                </div>

                <div>
                  <div className="flex items-center justify-between mb-1">
                    <label className="text-xs font-medium text-[var(--text-secondary)]">
                      AI 摘要
                    </label>
                    <button
                      type="button"
                      disabled={suggesting}
                      onClick={handleAiSuggest}
                      className="text-xs text-[var(--accent)] hover:underline inline-flex items-center gap-1 disabled:opacity-50 cursor-pointer"
                    >
                      <Sparkles className="h-3.5 w-3.5" />
                      {suggesting ? "生成中..." : "AI 建议摘要与归类"}
                    </button>
                  </div>
                  <textarea
                    rows={2}
                    value={aiSummary}
                    onChange={(e) => setAiSummary(e.target.value)}
                    placeholder="由 AI 自动生成或手动编辑..."
                    className="w-full rounded-lg border border-[var(--border-rule)] bg-[var(--bg-canvas)] px-3 py-2 text-xs leading-relaxed resize-y"
                  />
                </div>

                {suggestion && (
                  <div className="rounded-lg border border-[var(--accent)]/40 bg-[var(--accent-tint)] p-3 text-xs space-y-2">
                    <div className="font-medium text-[var(--accent)]">AI 归类建议</div>
                    {suggestion.summary && <p className="text-[var(--text-primary)]">{suggestion.summary}</p>}
                    <div className="flex flex-wrap gap-2 text-[var(--text-secondary)]">
                      {suggestion.suggested_category && (
                        <span>建议分类：{suggestion.suggested_category}</span>
                      )}
                      {suggestion.suggested_tags.length > 0 && (
                        <span>建议标签：{suggestion.suggested_tags.join("、")}</span>
                      )}
                    </div>
                    <div className="flex gap-2 pt-1">
                      <button
                        type="button"
                        onClick={applySuggestion}
                        className="h-7 px-2.5 rounded-md bg-[var(--accent)] text-white inline-flex items-center gap-1"
                      >
                        <Check className="h-3.5 w-3.5" />
                        一键采纳
                      </button>
                      <button
                        type="button"
                        onClick={() => setSuggestion(null)}
                        className="h-7 px-2.5 rounded-md text-[var(--text-secondary)] hover:bg-[var(--bg-surface)]"
                      >
                        忽略
                      </button>
                    </div>
                  </div>
                )}

                {detail.file_kind === "image" && detail.extracted_text_preview && (
                  <div className="rounded-lg border border-[var(--border-rule)] bg-[var(--bg-canvas)] p-3">
                    <div className="text-xs font-medium text-[var(--text-secondary)] mb-1">
                      视觉模型识别描述与 OCR
                    </div>
                    <p className="text-xs text-[var(--text-primary)] whitespace-pre-wrap leading-relaxed max-h-32 overflow-y-auto">
                      {detail.extracted_text_preview}
                    </p>
                  </div>
                )}
              </div>

              {/* Technical specification list */}
              <dl className="pt-4 border-t border-[var(--border-rule)] grid grid-cols-2 gap-y-2 gap-x-3 text-xs">
                <div>
                  <dt className="text-[var(--text-tertiary)]">原始文件名</dt>
                  <dd className="font-mono truncate mt-0.5" title={detail.original_filename}>
                    {detail.original_filename}
                  </dd>
                </div>
                <div>
                  <dt className="text-[var(--text-tertiary)]">文件归类 / 大小</dt>
                  <dd className="tabular-nums mt-0.5">
                    {fileKindLabel(detail.file_kind)} · {formatBytes(detail.file_size)}
                  </dd>
                </div>
                <div>
                  <dt className="text-[var(--text-tertiary)]">MIME 类型</dt>
                  <dd className="font-mono truncate mt-0.5" title={detail.mime_type}>
                    {detail.mime_type}
                  </dd>
                </div>
                <div>
                  <dt className="text-[var(--text-tertiary)]">上传时间</dt>
                  <dd className="tabular-nums mt-0.5">{formatDateTime(detail.created_at)}</dd>
                </div>
                <div className="col-span-2">
                  <dt className="text-[var(--text-tertiary)]">SHA-256 指纹</dt>
                  <dd className="font-mono text-[11px] break-all mt-0.5 text-[var(--text-secondary)]">
                    {detail.blob_sha256}
                  </dd>
                </div>
              </dl>
            </>
          ) : null}
        </div>

        {/* Sticky Action Footer */}
        {detail && (
          <div className="p-3.5 border-t border-[var(--border-rule)] bg-[var(--bg-surface)] flex items-center justify-between gap-2 shrink-0">
            <button
              type="button"
              onClick={handleDelete}
              className="h-9 px-3 rounded-lg text-sm text-[var(--status-error)] hover:bg-[var(--status-error-bg)] inline-flex items-center gap-1.5 cursor-pointer"
            >
              <Trash2 className="h-4 w-4" />
              删除
            </button>
            <div className="flex items-center gap-2">
              <a
                href={`/api/documents/${detail.id}/download`}
                className="h-9 px-3.5 rounded-lg border border-[var(--border-rule)] hover:bg-[var(--bg-hover)] text-sm inline-flex items-center gap-1.5"
              >
                <Download className="h-4 w-4" />
                下载
              </a>
              <button
                type="button"
                disabled={saving}
                onClick={handleSave}
                className="h-9 px-4 rounded-lg bg-[var(--accent)] hover:bg-[var(--accent-hover)] disabled:opacity-50 text-white text-sm font-medium inline-flex items-center gap-1.5 cursor-pointer"
              >
                <Save className="h-4 w-4" />
                {saving ? "保存中..." : "保存更改"}
              </button>
            </div>
          </div>
        )}
      </aside>

      {/* Lightbox for full-size image inspection */}
      {lightboxOpen && detail && detail.file_kind === "image" && (
        <div
          className="fixed inset-0 z-50 bg-black/85 flex flex-col items-center justify-center p-4"
          onClick={() => setLightboxOpen(false)}
        >
          <button
            type="button"
            onClick={() => setLightboxOpen(false)}
            className="absolute top-4 right-4 h-10 w-10 rounded-full bg-white/15 hover:bg-white/25 text-white flex items-center justify-center"
          >
            <X className="h-5 w-5" />
          </button>
          <img
            src={`/api/documents/${detail.id}/content`}
            alt={detail.title}
            className="max-w-full max-h-[88dvh] object-contain rounded"
            onClick={(e) => e.stopPropagation()}
          />
          <div className="mt-3 text-xs text-white/80 font-mono">
            {detail.original_filename} · {formatBytes(detail.file_size)}
          </div>
        </div>
      )}
    </>
  );
}
