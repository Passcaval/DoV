import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  Archive,
  ChevronLeft,
  ChevronRight,
  Download,
  FolderOpen,
  Grid,
  HardDrive,
  Image as ImageIcon,
  LayoutGrid,
  List,
  Lock,
  Menu,
  Moon,
  Plus,
  Search,
  Settings,
  Sparkles,
  Sun,
  Tag as TagIcon,
  Trash2,
  Upload,
  Wand2,
  X,
} from "lucide-react";
import { api, setUnauthorizedHandler, uploadFilesWithProgress, type UploadHandle } from "./api/client";
import type {
  AuthStatus,
  CategoryItem,
  DocumentItem,
  SearchHit,
  TagItem,
  VaultStats,
} from "./types";
import {
  cn,
  fileKindLabel,
  formatBytes,
  formatDateTime,
  indexStatusInfo,
} from "./lib/format";
import { AuthPage } from "./pages/AuthPage";
import { DocumentInspector } from "./components/DocumentInspector";
import { AiAssistantPanel } from "./components/AiAssistantPanel";
import { SettingsPanel } from "./components/SettingsPanel";
import { FileTypeIcon } from "./components/FileTypeIcon";

type ActiveView = "files" | "ai" | "settings";
type DisplayMode = "list" | "cards" | "gallery";
type SearchMode = "hybrid" | "keyword" | "semantic";

const PAGE_SIZE = 50;

const FILE_KIND_FILTERS = [
  { id: "all", label: "全部格式" },
  { id: "document", label: "文档" },
  { id: "image", label: "图片" },
  { id: "spreadsheet", label: "表格" },
  { id: "presentation", label: "演示文稿" },
  { id: "text", label: "文本/代码" },
  { id: "video", label: "视频" },
  { id: "audio", label: "音频" },
  { id: "archive", label: "压缩包" },
  { id: "other", label: "其他二进制" },
];

export default function App() {
  // Auth state
  const [authLoading, setAuthLoading] = useState(true);
  const [authStatus, setAuthStatus] = useState<AuthStatus>({
    initialized: true,
    authenticated: false,
  });

  // Theme
  const [dark, setDark] = useState(() => localStorage.getItem("docvault_theme") === "dark");

  // Navigation & filters
  const [activeView, setActiveView] = useState<ActiveView>("files");
  const [selectedCategoryId, setSelectedCategoryId] = useState<string | null>(null);
  const [selectedTagId, setSelectedTagId] = useState<string | null>(null);
  const [fileKind, setFileKind] = useState<string>("all");
  const [sort, setSort] = useState<string>("created_desc");
  const [displayMode, setDisplayMode] = useState<DisplayMode>("list");
  const [mobileMenuOpen, setMobileMenuOpen] = useState(false);

  // Search state
  const [searchInput, setSearchInput] = useState("");
  const [activeQuery, setActiveQuery] = useState("");
  const [searchMode, setSearchMode] = useState<SearchMode>("hybrid");
  const [searchHits, setSearchHits] = useState<SearchHit[] | null>(null);
  const [effectiveSearchMode, setEffectiveSearchMode] = useState<string>("hybrid");
  const searchInputRef = useRef<HTMLInputElement | null>(null);

  // Data state
  const [categories, setCategories] = useState<CategoryItem[]>([]);
  const [tags, setTags] = useState<TagItem[]>([]);
  const [documents, setDocuments] = useState<DocumentItem[]>([]);
  const [totalDocs, setTotalDocs] = useState(0);
  const [page, setPage] = useState(1);
  const [stats, setStats] = useState<VaultStats | null>(null);
  const [loadingDocs, setLoadingDocs] = useState(false);
  const [loadError, setLoadError] = useState<string | null>(null);
  const listScrollRef = useRef<HTMLDivElement | null>(null);

  // Inspector, Drag-to-Tag & Tag creation
  const [selectedDocId, setSelectedDocId] = useState<string | null>(null);
  const [draggingDocId, setDraggingDocId] = useState<string | null>(null);
  const [dragOverTagId, setDragOverTagId] = useState<string | null>(null);
  const [organizing, setOrganizing] = useState(false);
  const [newTagText, setNewTagText] = useState("");
  const [addingTag, setAddingTag] = useState(false);

  // Upload state
  const fileInputRef = useRef<HTMLInputElement | null>(null);
  const [draggingFiles, setDraggingFiles] = useState(false);
  const [uploadState, setUploadState] = useState<{
    count: number;
    percent: number;
    handle: UploadHandle;
  } | null>(null);

  // Toast feedback
  const [toast, setToast] = useState<{ msg: string; tone: "success" | "error" } | null>(null);

  const notify = useCallback((msg: string, tone: "success" | "error" = "success") => {
    setToast({ msg, tone });
  }, []);

  useEffect(() => {
    if (!toast) return;
    const t = setTimeout(() => setToast(null), 3500);
    return () => clearTimeout(t);
  }, [toast]);

  useEffect(() => {
    document.documentElement.classList.toggle("dark", dark);
    localStorage.setItem("docvault_theme", dark ? "dark" : "light");
  }, [dark]);

  // Global 401 listener -> return cleanly to Vault Lock Screen
  useEffect(() => {
    setUnauthorizedHandler(() => {
      setAuthStatus((prev) => ({ ...prev, authenticated: false }));
    });
  }, []);

  // Keyboard shortcut Ctrl+K -> focus search
  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "k") {
        e.preventDefault();
        setActiveView("files");
        setTimeout(() => searchInputRef.current?.focus(), 0);
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, []);

  // Initial auth check
  const checkAuth = useCallback(async () => {
    setAuthLoading(true);
    try {
      const status = await api.authStatus();
      setAuthStatus(status);
    } catch {
      setAuthStatus({ initialized: true, authenticated: false });
    } finally {
      setAuthLoading(false);
    }
  }, []);

  useEffect(() => {
    void checkAuth();
  }, [checkAuth]);

  const extensionCategories = useMemo(() => {
    const extItems = categories.filter(
      (c) => c.system_key !== "builtin_ext_root" && (c.is_builtin || c.document_count > 0),
    );
    return [...extItems].sort((a, b) => {
      const aOther = a.system_key === "ext:__OTHER__" || a.name === "其他";
      const bOther = b.system_key === "ext:__OTHER__" || b.name === "其他";
      if (aOther !== bOther) return aOther ? 1 : -1;
      return b.document_count - a.document_count || a.name.localeCompare(b.name, "zh-CN");
    });
  }, [categories]);

  const refreshMeta = useCallback(async () => {
    try {
      const [cats, tgs, st] = await Promise.all([
        api.listCategories(),
        api.listTags(),
        api.getStats(),
      ]);
      setCategories(cats);
      setTags(tgs);
      setStats(st);
    } catch {
      // handled via global 401 or silent retry
    }
  }, []);

  const refreshDocuments = useCallback(async () => {
    setLoadingDocs(true);
    setLoadError(null);
    try {
      if (activeQuery.trim()) {
        const res = await api.search({
          q: activeQuery.trim(),
          mode: searchMode,
          category_id: selectedCategoryId,
          tag_id: selectedTagId,
          file_kind: fileKind,
          page,
          page_size: PAGE_SIZE,
        });
        setSearchHits(res.hits);
        setEffectiveSearchMode(res.effective_mode);
        setTotalDocs(res.total);
      } else {
        setSearchHits(null);
        const res = await api.listDocuments({
          category_id: selectedCategoryId,
          tag_id: selectedTagId,
          file_kind: fileKind,
          sort,
          page,
          page_size: PAGE_SIZE,
        });
        setDocuments(res.items);
        setTotalDocs(res.total);
      }
    } catch (err) {
      setLoadError(err instanceof Error ? err.message : "加载文档列表失败");
    } finally {
      setLoadingDocs(false);
    }
  }, [activeQuery, searchMode, selectedCategoryId, selectedTagId, fileKind, sort, page]);

  // Reset to page 1 when filters or query change
  useEffect(() => {
    setPage(1);
  }, [activeQuery, searchMode, selectedCategoryId, selectedTagId, fileKind, sort]);

  useEffect(() => {
    if (!authStatus.authenticated) return;
    void refreshMeta();
  }, [authStatus.authenticated, refreshMeta]);

  useEffect(() => {
    if (!authStatus.authenticated) return;
    void refreshDocuments();
  }, [authStatus.authenticated, refreshDocuments]);

  // Poll stats & document index status gently while background jobs are running
  useEffect(() => {
    if (!authStatus.authenticated || !stats || stats.queued_jobs === 0) return;
    const timer = setInterval(() => {
      void refreshMeta();
      if (!activeQuery.trim()) {
        void refreshDocuments();
      }
    }, 4000);
    return () => clearInterval(timer);
  }, [authStatus.authenticated, stats, activeQuery, refreshMeta, refreshDocuments]);

  const handleUploadFiles = async (fileList: FileList | File[]) => {
    const files = Array.from(fileList);
    if (files.length === 0) return;

    const handle = uploadFilesWithProgress(
      files,
      {
        tagIds: selectedTagId ? [selectedTagId] : undefined,
        autoClassify: true,
      },
      (percent) => {
        setUploadState((prev) => (prev ? { ...prev, percent } : null));
      },
    );

    setUploadState({ count: files.length, percent: 0, handle });
    try {
      const created = await handle.promise;
      notify(`已上传 ${created.length} 个文件，后台正在生成缩略图与 AI 索引`, "success");
      await Promise.all([refreshDocuments(), refreshMeta()]);
    } catch (err) {
      notify(err instanceof Error ? err.message : "上传失败", "error");
    } finally {
      setUploadState(null);
    }
  };

  const handleDropToTag = async (docId: string, tagId: string, tagName: string) => {
    try {
      const detail = await api.getDocument(docId);
      const nextTagIds = Array.from(new Set([...detail.tags.map((t) => t.id), tagId]));
      await api.updateDocument(docId, { tag_ids: nextTagIds });
      notify(`已将文档归入标签「${tagName}」`, "success");
      await Promise.all([refreshDocuments(), refreshMeta()]);
    } catch (err) {
      notify(err instanceof Error ? err.message : "添加标签失败", "error");
    }
  };

  const handleDocDragStart = (e: React.DragEvent, docId: string) => {
    setDraggingDocId(docId);
    e.dataTransfer.setData("application/x-docvault-doc", docId);
    e.dataTransfer.setData("text/plain", `docvault:${docId}`);
    e.dataTransfer.effectAllowed = "move";
  };

  const handleDocDragEnd = () => {
    setDraggingDocId(null);
    setDragOverTagId(null);
  };

  const handleAutoClassifyUncategorized = async () => {
    setOrganizing(true);
    try {
      const res = await api.autoClassifyUncategorized();
      if (res.classified === 0) {
        notify("全部文档均已按扩展名分类，无需整理", "success");
      } else {
        notify(`已将 ${res.classified} 份文档按扩展名自动分类，正在同步检索索引`, "success");
        await Promise.all([refreshDocuments(), refreshMeta()]);
      }
    } catch (err) {
      notify(err instanceof Error ? err.message : "自动整理失败", "error");
    } finally {
      setOrganizing(false);
    }
  };

  const handleCreateTag = async (name: string): Promise<TagItem> => {
    const tag = await api.createTag(name);
    await refreshMeta();
    return tag;
  };

  const handleSidebarCreateTag = async (e: React.FormEvent) => {
    e.preventDefault();
    const clean = newTagText.trim().replace(/^#/, "");
    if (!clean) return;
    try {
      await handleCreateTag(clean);
      setNewTagText("");
      setAddingTag(false);
      notify(`已创建标签「${clean}」`, "success");
    } catch (err) {
      notify(err instanceof Error ? err.message : "创建标签失败", "error");
    }
  };

  const handleDeleteTag = async (id: string, name: string) => {
    if (!window.confirm(`确定删除标签「${name}」吗？`)) return;
    try {
      await api.deleteTag(id);
      if (selectedTagId === id) setSelectedTagId(null);
      await Promise.all([refreshMeta(), refreshDocuments()]);
      notify("标签已删除", "success");
    } catch (err) {
      notify(err instanceof Error ? err.message : "删除标签失败", "error");
    }
  };

  const handleLockVault = async () => {
    try {
      await api.logout();
    } finally {
      setSelectedDocId(null);
      setAuthStatus((prev) => ({ ...prev, authenticated: false }));
    }
  };

  const clearAllFilters = () => {
    setSelectedCategoryId(null);
    setSelectedTagId(null);
    setFileKind("all");
    setSearchInput("");
    setActiveQuery("");
  };

  const activeCategoryName = useMemo(() => {
    if (selectedCategoryId) {
      return categories.find((c) => c.id === selectedCategoryId)?.name ?? "扩展名分类";
    }
    if (selectedTagId) {
      const tag = tags.find((t) => t.id === selectedTagId);
      return tag ? `#${tag.name}` : "标签归类";
    }
    if (fileKind === "image") return "图片";
    return "全部文档";
  }, [selectedCategoryId, selectedTagId, fileKind, categories, tags]);

  // 1. Initial auth check skeleton
  if (authLoading) {
    return (
      <div className="min-h-[100dvh] flex items-center justify-center bg-[var(--bg-canvas)]">
        <div className="w-64 space-y-3">
          <div className="h-6 rounded skeleton-box" />
          <div className="h-4 w-40 rounded skeleton-box" />
        </div>
      </div>
    );
  }

  // 2. Permission gate -> Vault Lock / Setup screen
  if (!authStatus.authenticated) {
    return (
      <AuthPage
        initialized={authStatus.initialized}
        onAuthenticated={() => setAuthStatus({ initialized: true, authenticated: true })}
      />
    );
  }

  const displayedItems: Array<DocumentItem | SearchHit> = searchHits ?? documents;

  const sidebarContent = (
    <div className="flex flex-col h-full bg-[var(--bg-canvas)]">
      {/* Brand header */}
      <div className="h-14 px-4 border-b border-[var(--border-rule)] flex items-center justify-between shrink-0">
        <button
          type="button"
          onClick={() => {
            setActiveView("files");
            clearAllFilters();
            setMobileMenuOpen(false);
          }}
          className="flex items-center gap-2.5 cursor-pointer"
        >
          <div className="h-7 w-7 rounded-md bg-[var(--accent)] text-white flex items-center justify-center">
            <Archive className="h-4 w-4" />
          </div>
          <span className="font-semibold tracking-tight text-[15px]">DocVault</span>
        </button>

        <div className="flex items-center gap-1">
          <button
            type="button"
            title={dark ? "切换浅色模式" : "切换深色模式"}
            onClick={() => setDark((d) => !d)}
            className="h-8 w-8 rounded-md flex items-center justify-center text-[var(--text-secondary)] hover:bg-[var(--bg-hover)] cursor-pointer"
          >
            {dark ? <Sun className="h-4 w-4" /> : <Moon className="h-4 w-4" />}
          </button>
          <button
            type="button"
            title="锁定并退出"
            onClick={handleLockVault}
            className="h-8 w-8 rounded-md flex items-center justify-center text-[var(--text-secondary)] hover:bg-[var(--status-error-bg)] hover:text-[var(--status-error)] cursor-pointer"
          >
            <Lock className="h-4 w-4" />
          </button>
        </div>
      </div>

      {/* Navigation scroll area */}
      <div className="flex-1 overflow-y-auto px-2.5 py-3 space-y-5">
        {/* Primary smart views */}
        <nav className="space-y-0.5" aria-label="主导航">
          <button
            type="button"
            onClick={() => {
              setActiveView("files");
              setSelectedCategoryId(null);
              setSelectedTagId(null);
              setFileKind("all");
              setMobileMenuOpen(false);
            }}
            className={cn(
              "w-full h-9 px-2.5 rounded-md flex items-center justify-between text-sm cursor-pointer",
              activeView === "files" && !selectedCategoryId && fileKind === "all" && !selectedTagId
                ? "bg-[var(--accent-tint)] text-[var(--accent)] font-medium"
                : "text-[var(--text-primary)] hover:bg-[var(--bg-hover)]",
            )}
          >
            <span className="flex items-center gap-2.5">
              <FolderOpen className="h-4 w-4" />
              全部文档
            </span>
            <span className="text-xs tabular-nums text-[var(--text-tertiary)]">
              {stats?.total_documents ?? 0}
            </span>
          </button>

          <button
            type="button"
            onClick={() => {
              setActiveView("files");
              setSelectedCategoryId(null);
              setSelectedTagId(null);
              setFileKind("image");
              setDisplayMode("gallery");
              setMobileMenuOpen(false);
            }}
            className={cn(
              "w-full h-9 px-2.5 rounded-md flex items-center gap-2.5 text-sm cursor-pointer",
              activeView === "files" && fileKind === "image"
                ? "bg-[var(--accent-tint)] text-[var(--accent)] font-medium"
                : "text-[var(--text-primary)] hover:bg-[var(--bg-hover)]",
            )}
          >
            <ImageIcon className="h-4 w-4" />
            图片
          </button>

          <button
            type="button"
            onClick={() => {
              setActiveView("ai");
              setMobileMenuOpen(false);
            }}
            className={cn(
              "w-full h-9 px-2.5 rounded-md flex items-center gap-2.5 text-sm cursor-pointer",
              activeView === "ai"
                ? "bg-[var(--accent-tint)] text-[var(--accent)] font-medium"
                : "text-[var(--text-primary)] hover:bg-[var(--bg-hover)]",
            )}
          >
            <Sparkles className="h-4 w-4" />
            AI 问答检索
          </button>

          <button
            type="button"
            onClick={() => {
              setActiveView("settings");
              setMobileMenuOpen(false);
            }}
            className={cn(
              "w-full h-9 px-2.5 rounded-md flex items-center gap-2.5 text-sm cursor-pointer",
              activeView === "settings"
                ? "bg-[var(--accent-tint)] text-[var(--accent)] font-medium"
                : "text-[var(--text-primary)] hover:bg-[var(--bg-hover)]",
            )}
          >
            <Settings className="h-4 w-4" />
            系统设置
          </button>
        </nav>

        {/* Built-in Extension Classification (icon-free flat list + always-visible Organize button) */}
        <div className="pt-3 border-t border-[var(--border-rule)]">
          <div className="flex items-center justify-between px-2 mb-1.5">
            <span className="text-xs font-medium text-[var(--text-secondary)]">按扩展名分类</span>
            <button
              type="button"
              disabled={organizing}
              onClick={() => void handleAutoClassifyUncategorized()}
              title="扫描并将未分类或未对齐文档按扩展名自动归档"
              className="h-6 px-2 rounded-md border border-[var(--border-rule)] bg-[var(--bg-surface)] hover:border-[var(--accent)] hover:text-[var(--accent)] disabled:opacity-50 flex items-center gap-1 text-[11px] font-medium text-[var(--text-secondary)] cursor-pointer"
            >
              <Wand2 className={cn("h-3 w-3", organizing && "animate-spin")} />
              {organizing ? "整理中" : "一键整理"}
            </button>
          </div>

          {extensionCategories.length === 0 ? (
            <div className="px-2 py-2 text-xs text-[var(--text-tertiary)]">
              上传文件后将按扩展名自动归类，无扩展名归入「其他」。
            </div>
          ) : (
            <div className="space-y-0.5">
              {extensionCategories.map((cat) => {
                const active = activeView === "files" && selectedCategoryId === cat.id;
                return (
                  <button
                    key={cat.id}
                    type="button"
                    onClick={() => {
                      setActiveView("files");
                      setSelectedCategoryId(active ? null : cat.id);
                      setMobileMenuOpen(false);
                    }}
                    className={cn(
                      "w-full h-8 px-2.5 rounded-md flex items-center justify-between text-xs cursor-pointer",
                      active
                        ? "bg-[var(--accent-tint)] text-[var(--accent)] font-medium"
                        : "text-[var(--text-primary)] hover:bg-[var(--bg-hover)]",
                    )}
                  >
                    <span className="truncate font-mono">{cat.name}</span>
                    <span className="tabular-nums text-[var(--text-tertiary)]">
                      {cat.document_count}
                    </span>
                  </button>
                );
              })}
            </div>
          )}
        </div>

        {/* User Thematic Tags (learning, entertainment, etc. — supports drag-to-tag) */}
        <div className="pt-3 border-t border-[var(--border-rule)]">
          <div className="flex items-center justify-between px-2 mb-1.5">
            <span className="text-xs font-medium text-[var(--text-secondary)]">标签归类</span>
            <button
              type="button"
              onClick={() => setAddingTag((v) => !v)}
              className="h-6 px-1.5 rounded flex items-center gap-1 text-xs text-[var(--text-secondary)] hover:bg-[var(--bg-hover)] cursor-pointer"
            >
              <Plus className="h-3.5 w-3.5" />
              新建
            </button>
          </div>

          {addingTag && (
            <form onSubmit={handleSidebarCreateTag} className="px-2 mb-2 flex gap-1">
              <input
                type="text"
                autoFocus
                value={newTagText}
                onChange={(e) => setNewTagText(e.target.value)}
                placeholder="如：学习、娱乐、工作"
                className="flex-1 min-w-0 h-7 rounded border border-[var(--border-strong)] bg-[var(--bg-surface)] px-2 text-xs"
              />
              <button
                type="submit"
                className="h-7 px-2 rounded bg-[var(--accent)] text-white text-xs shrink-0"
              >
                确定
              </button>
            </form>
          )}

          {tags.length === 0 ? (
            <div className="px-2 py-2 text-xs text-[var(--text-tertiary)]">
              新建标签（如学习、娱乐）对文档归类，支持直接拖入文档打标。
            </div>
          ) : (
            <div className="space-y-0.5">
              {tags.map((tag) => {
                const active = activeView === "files" && selectedTagId === tag.id;
                const isDragTarget = dragOverTagId === tag.id;
                return (
                  <div
                    key={tag.id}
                    onDragEnter={(e) => {
                      if (
                        draggingDocId ||
                        Array.from(e.dataTransfer.types || []).includes("application/x-docvault-doc")
                      ) {
                        e.preventDefault();
                        e.dataTransfer.dropEffect = "move";
                        setDragOverTagId(tag.id);
                      }
                    }}
                    onDragOver={(e) => {
                      if (
                        draggingDocId ||
                        Array.from(e.dataTransfer.types || []).includes("application/x-docvault-doc")
                      ) {
                        e.preventDefault();
                        e.dataTransfer.dropEffect = "move";
                        if (dragOverTagId !== tag.id) setDragOverTagId(tag.id);
                      }
                    }}
                    onDragLeave={(e) => {
                      if (!e.currentTarget.contains(e.relatedTarget as Node | null)) {
                        if (dragOverTagId === tag.id) setDragOverTagId(null);
                      }
                    }}
                    onDrop={(e) => {
                      const raw =
                        e.dataTransfer.getData("application/x-docvault-doc") ||
                        e.dataTransfer.getData("text/plain") ||
                        draggingDocId ||
                        "";
                      const docId = raw.replace(/^docvault:/, "").trim();
                      if (!docId) return;
                      e.preventDefault();
                      e.stopPropagation();
                      setDragOverTagId(null);
                      setDraggingDocId(null);
                      void handleDropToTag(docId, tag.id, tag.name);
                    }}
                    onClick={() => {
                      setActiveView("files");
                      setSelectedTagId(active ? null : tag.id);
                      setMobileMenuOpen(false);
                    }}
                    className={cn(
                      "group h-8 px-2 rounded-md flex items-center justify-between text-xs cursor-pointer",
                      active
                        ? "bg-[var(--accent-tint)] text-[var(--accent)] font-medium"
                        : "text-[var(--text-primary)] hover:bg-[var(--bg-hover)]",
                      isDragTarget && "ring-2 ring-[var(--accent)] bg-[var(--accent-tint)]",
                    )}
                  >
                    <span className="flex items-center gap-1.5 truncate">
                      <TagIcon className="h-3.5 w-3.5 shrink-0 text-[var(--text-secondary)]" />
                      <span className="truncate">{tag.name}</span>
                    </span>
                    <span className="tabular-nums text-[var(--text-tertiary)] group-hover:hidden">
                      {tag.document_count}
                    </span>
                    <button
                      type="button"
                      title="删除标签"
                      onClick={(e) => {
                        e.stopPropagation();
                        void handleDeleteTag(tag.id, tag.name);
                      }}
                      className="hidden group-hover:flex h-6 w-6 items-center justify-center rounded hover:bg-[var(--status-error-bg)] hover:text-[var(--status-error)]"
                    >
                      <Trash2 className="h-3 w-3" />
                    </button>
                  </div>
                );
              })}
            </div>
          )}
        </div>
      </div>

      {/* Bottom compact status footer */}
      <div className="p-3 border-t border-[var(--border-rule)] text-xs text-[var(--text-secondary)] space-y-1.5 shrink-0">
        <div className="flex items-center justify-between">
          <span className="inline-flex items-center gap-1.5">
            <HardDrive className="h-3.5 w-3.5" />
            已用空间
          </span>
          <span className="font-mono tabular-nums text-[var(--text-primary)]">
            {stats ? formatBytes(stats.unique_blob_bytes) : "—"}
          </span>
        </div>
        <div className="flex items-center justify-between text-[11px]">
          <span>AI 检索索引</span>
          {stats && stats.queued_jobs > 0 ? (
            <span className="text-[var(--status-pending)] tabular-nums">
              队列处理中 ({stats.queued_jobs})
            </span>
          ) : stats?.ai_configured ? (
            <span className="text-[var(--status-ready)] tabular-nums">
              已就绪 ({stats.indexed_ready}/{stats.total_documents})
            </span>
          ) : (
            <button
              type="button"
              onClick={() => setActiveView("settings")}
              className="text-[var(--accent)] hover:underline cursor-pointer"
            >
              未配置 API
            </button>
          )}
        </div>
      </div>
    </div>
  );

  return (
    <div className="h-[100dvh] flex overflow-hidden bg-[var(--bg-canvas)] text-[var(--text-primary)]">
      {/* Desktop Left Sidebar */}
      <aside className="hidden lg:block w-64 shrink-0 border-r border-[var(--border-rule)] h-full">
        {sidebarContent}
      </aside>

      {/* Mobile Slide-Over Sidebar */}
      {mobileMenuOpen && (
        <div
          className="fixed inset-0 z-50 lg:hidden bg-black/45 flex"
          onClick={() => setMobileMenuOpen(false)}
        >
          <div
            className="w-72 max-w-[85vw] h-full border-r border-[var(--border-rule)] shadow-xl"
            onClick={(e) => e.stopPropagation()}
          >
            {sidebarContent}
          </div>
        </div>
      )}

      {/* Center Stage */}
      <main
        className="flex-1 min-w-0 flex flex-col h-full bg-[var(--bg-surface)] relative"
        onDragOver={(e) => {
          if (!draggingDocId && Array.from(e.dataTransfer.types || []).includes("Files")) {
            e.preventDefault();
            setDraggingFiles(true);
          }
        }}
        onDragLeave={(e) => {
          if (e.currentTarget === e.target) setDraggingFiles(false);
        }}
        onDrop={(e) => {
          if (!draggingDocId && e.dataTransfer.files && e.dataTransfer.files.length > 0) {
            e.preventDefault();
            setDraggingFiles(false);
            setActiveView("files");
            void handleUploadFiles(e.dataTransfer.files);
          }
        }}
      >
        {/* Top compact bar */}
        <header className="h-14 px-3 sm:px-5 border-b border-[var(--border-rule)] flex items-center gap-2.5 shrink-0">
          <button
            type="button"
            onClick={() => setMobileMenuOpen(true)}
            aria-label="打开导航菜单"
            className="lg:hidden h-10 w-10 rounded-lg flex items-center justify-center text-[var(--text-secondary)] hover:bg-[var(--bg-hover)] shrink-0"
          >
            <Menu className="h-5 w-5" />
          </button>

          {/* Search bar */}
          <form
            onSubmit={(e) => {
              e.preventDefault();
              setActiveView("files");
              setActiveQuery(searchInput.trim());
            }}
            className="flex-1 min-w-0 flex items-center gap-2"
          >
            <div className="relative flex-1 max-w-xl">
              <Search className="h-4 w-4 text-[var(--text-tertiary)] absolute left-3 top-1/2 -translate-y-1/2 pointer-events-none" />
              <input
                ref={searchInputRef}
                type="search"
                value={searchInput}
                onChange={(e) => {
                  const val = e.target.value;
                  setSearchInput(val);
                  if (val.trim() === "") setActiveQuery("");
                }}
                placeholder="搜索文件名、文档正文、图片描述或语义问题... (Ctrl+K)"
                className="w-full h-9 rounded-lg border border-[var(--border-rule)] bg-[var(--bg-canvas)] pl-9 pr-8 text-sm placeholder:text-[var(--text-tertiary)]"
              />
              {searchInput && (
                <button
                  type="button"
                  onClick={() => {
                    setSearchInput("");
                    setActiveQuery("");
                  }}
                  aria-label="清空搜索"
                  className="absolute right-2 top-1/2 -translate-y-1/2 h-5 w-5 rounded flex items-center justify-center text-[var(--text-tertiary)] hover:text-[var(--text-primary)]"
                >
                  <X className="h-3.5 w-3.5" />
                </button>
              )}
            </div>

            {/* Search mode segmented toggle (desktop) */}
            <div className="hidden md:inline-flex rounded-lg bg-[var(--bg-subtle)] p-0.5 text-xs shrink-0">
              {(
                [
                  { id: "hybrid", label: "混合" },
                  { id: "keyword", label: "关键词" },
                  { id: "semantic", label: "语义" },
                ] as const
              ).map((m) => (
                <button
                  key={m.id}
                  type="button"
                  onClick={() => setSearchMode(m.id)}
                  className={cn(
                    "h-7 px-2.5 rounded-md font-medium cursor-pointer",
                    searchMode === m.id
                      ? "bg-[var(--bg-surface)] text-[var(--text-primary)] shadow-xs"
                      : "text-[var(--text-secondary)] hover:text-[var(--text-primary)]",
                  )}
                >
                  {m.label}
                </button>
              ))}
            </div>
          </form>

          {/* Primary Upload CTA */}
          <input
            ref={fileInputRef}
            type="file"
            multiple
            className="hidden"
            onChange={(e) => {
              if (e.target.files) {
                void handleUploadFiles(e.target.files);
                e.target.value = "";
              }
            }}
          />
          <button
            type="button"
            aria-label="上传文件"
            onClick={() => fileInputRef.current?.click()}
            className="h-9 px-3.5 rounded-lg bg-[var(--accent)] hover:bg-[var(--accent-hover)] active:translate-y-[0.5px] text-white text-sm font-medium inline-flex items-center gap-1.5 shrink-0 cursor-pointer"
          >
            <Upload className="h-4 w-4" />
            <span className="hidden sm:inline">上传文件</span>
          </button>
        </header>

        {/* Workspace content switch */}
        {activeView === "ai" ? (
          <div className="flex-1 min-h-0">
            <AiAssistantPanel
              extensionCategories={extensionCategories}
              aiConfigured={Boolean(stats?.ai_configured)}
              onSelectDocument={(id) => setSelectedDocId(id)}
              onOpenSettings={() => setActiveView("settings")}
            />
          </div>
        ) : activeView === "settings" ? (
          <div className="flex-1 min-h-0">
            <SettingsPanel
              stats={stats}
              onRefreshStats={() => void refreshMeta()}
              onNotify={notify}
            />
          </div>
        ) : (
          <>
            {/* Sub-toolbar: breadcrumb, file kind filters, sort & view switcher */}
            <div className="px-4 sm:px-5 py-2.5 border-b border-[var(--border-rule)] flex flex-wrap items-center justify-between gap-2.5 bg-[var(--bg-surface)] shrink-0">
              <div className="flex items-center gap-2 min-w-0">
                <h1 className="text-sm font-semibold truncate">
                  {activeQuery ? `检索「${activeQuery}」` : activeCategoryName}
                </h1>
                <span className="text-xs text-[var(--text-tertiary)] tabular-nums">
                  {totalDocs} 项
                </span>
                {activeQuery && (
                  <span className="text-xs px-2 py-0.5 rounded bg-[var(--bg-subtle)] text-[var(--text-secondary)]">
                    {effectiveSearchMode === "hybrid"
                      ? "混合检索"
                      : effectiveSearchMode === "semantic"
                        ? "语义检索"
                        : "关键词检索"}
                  </span>
                )}
                {selectedTagId && (
                  <button
                    type="button"
                    onClick={() => setSelectedTagId(null)}
                    className="text-xs px-2 py-0.5 rounded bg-[var(--accent-tint)] text-[var(--accent)] inline-flex items-center gap-1 cursor-pointer"
                  >
                    #{tags.find((t) => t.id === selectedTagId)?.name}
                    <X className="h-3 w-3" />
                  </button>
                )}
              </div>

              <div className="flex items-center gap-2">
                <select
                  aria-label="按文件大类筛选"
                  value={fileKind}
                  onChange={(e) => setFileKind(e.target.value)}
                  className="h-8 rounded-md border border-[var(--border-rule)] bg-[var(--bg-canvas)] px-2 py-0 text-xs leading-8"
                >
                  {FILE_KIND_FILTERS.map((f) => (
                    <option key={f.id} value={f.id}>
                      {f.label}
                    </option>
                  ))}
                </select>

                {!activeQuery && (
                  <select
                    aria-label="排序方式"
                    value={sort}
                    onChange={(e) => setSort(e.target.value)}
                    className="h-8 rounded-md border border-[var(--border-rule)] bg-[var(--bg-canvas)] px-2 py-0 text-xs leading-8"
                  >
                    <option value="created_desc">最新上传</option>
                    <option value="created_asc">最早上传</option>
                    <option value="size_desc">体积从大到小</option>
                    <option value="title_asc">名称 A-Z</option>
                  </select>
                )}

                {/* Display Mode Segmented Control */}
                <div className="inline-flex items-center h-8 rounded-md bg-[var(--bg-subtle)] p-0.5">
                  {(
                    [
                      { id: "list", icon: List, title: "列表视图" },
                      { id: "cards", icon: LayoutGrid, title: "卡片视图" },
                      { id: "gallery", icon: Grid, title: "画廊视图" },
                    ] as const
                  ).map((item) => {
                    const Icon = item.icon;
                    return (
                      <button
                        key={item.id}
                        type="button"
                        title={item.title}
                        onClick={() => setDisplayMode(item.id)}
                        className={cn(
                          "h-7 w-7 rounded flex items-center justify-center cursor-pointer",
                          displayMode === item.id
                            ? "bg-[var(--bg-surface)] text-[var(--text-primary)] shadow-xs"
                            : "text-[var(--text-secondary)] hover:text-[var(--text-primary)]",
                        )}
                      >
                        <Icon className="h-3.5 w-3.5" />
                      </button>
                    );
                  })}
                </div>
              </div>
            </div>

            {/* Document listing area */}
            <div ref={listScrollRef} className="flex-1 overflow-y-auto">
              {loadingDocs ? (
                <div className="p-5 space-y-3">
                  {Array.from({ length: 7 }).map((_, i) => (
                    <div key={i} className="h-12 rounded-lg skeleton-box" />
                  ))}
                </div>
              ) : loadError ? (
                <div className="p-6 max-w-md mx-auto text-center space-y-3">
                  <div className="rounded-lg border border-[var(--status-error)]/30 bg-[var(--status-error-bg)] p-4 text-sm text-[var(--status-error)]">
                    {loadError}
                  </div>
                  <button
                    type="button"
                    onClick={() => void refreshDocuments()}
                    className="h-9 px-4 rounded-lg border border-[var(--border-strong)] text-sm hover:bg-[var(--bg-hover)] cursor-pointer"
                  >
                    重新加载
                  </button>
                </div>
              ) : displayedItems.length === 0 ? (
                <div className="h-full flex flex-col items-center justify-center p-8 text-center">
                  <div className="h-12 w-12 rounded-xl bg-[var(--bg-subtle)] text-[var(--text-secondary)] flex items-center justify-center mb-3">
                    <Archive className="h-6 w-6" />
                  </div>
                  <h2 className="text-base font-semibold">
                    {activeQuery ? "没有匹配当前检索条件的文件" : "这里还没有存放任何文档"}
                  </h2>
                  <p className="text-sm text-[var(--text-secondary)] mt-1 max-w-sm">
                    {activeQuery
                      ? "可以尝试切换「关键词 / 语义」检索模式，或清除分类与文件类型筛选。"
                      : "拖入任意格式的文档、PDF、Office、图片、音视频或压缩包到此窗口，即可立即存储并建立索引。"}
                  </p>
                  <div className="mt-5 flex items-center gap-2.5">
                    {activeQuery || selectedCategoryId || selectedTagId || fileKind !== "all" ? (
                      <button
                        type="button"
                        onClick={clearAllFilters}
                        className="h-9 px-4 rounded-lg border border-[var(--border-strong)] text-sm hover:bg-[var(--bg-hover)] cursor-pointer"
                      >
                        清除筛选条件
                      </button>
                    ) : null}
                    <button
                      type="button"
                      onClick={() => fileInputRef.current?.click()}
                      className="h-9 px-4 rounded-lg bg-[var(--accent)] hover:bg-[var(--accent-hover)] text-white text-sm font-medium inline-flex items-center gap-1.5 cursor-pointer"
                    >
                      <Upload className="h-4 w-4" />
                      上传文件
                    </button>
                  </div>
                </div>
              ) : displayMode === "list" ? (
                <div className="divide-y divide-[var(--border-rule)]">
                  {displayedItems.map((doc) => {
                    const selected = selectedDocId === doc.id;
                    const st = indexStatusInfo(doc.index_status);
                    const snippet = "snippet" in doc ? doc.snippet : doc.ai_summary;
                    return (
                      <div
                        key={doc.id}
                        draggable
                        onDragStart={(e) => handleDocDragStart(e, doc.id)}
                        onDragEnd={handleDocDragEnd}
                        onClick={() => setSelectedDocId(doc.id)}
                        className={cn(
                          "px-4 sm:px-5 py-3 flex items-center gap-3.5 cursor-pointer",
                          selected
                            ? "bg-[var(--accent-tint)]"
                            : "hover:bg-[var(--bg-hover)]",
                        )}
                      >
                        {/* Thumbnail or type icon */}
                        {doc.has_thumbnail ? (
                          <img
                            src={`/api/documents/${doc.id}/thumbnail`}
                            alt=""
                            loading="lazy"
                            draggable={false}
                            className="h-10 w-10 rounded-md object-cover border border-[var(--border-rule)] shrink-0 bg-[var(--bg-canvas)]"
                          />
                        ) : (
                          <div className="h-10 w-10 rounded-md bg-[var(--bg-canvas)] border border-[var(--border-rule)] flex items-center justify-center shrink-0">
                            <FileTypeIcon kind={doc.file_kind} className="h-5 w-5" />
                          </div>
                        )}

                        {/* Primary info */}
                        <div className="min-w-0 flex-1">
                          <div className="flex items-center gap-2">
                            <span className="font-medium text-sm truncate text-[var(--text-primary)]">
                              {doc.title}
                            </span>
                            {doc.extension &&
                              !doc.title.toLowerCase().endsWith(`.${doc.extension.toLowerCase()}`) && (
                                <span className="font-mono text-[11px] uppercase text-[var(--text-tertiary)] shrink-0">
                                  .{doc.extension}
                                </span>
                              )}
                          </div>
                          {snippet && (
                            <p className="text-xs text-[var(--text-secondary)] truncate mt-0.5">
                              {snippet}
                            </p>
                          )}
                          <div className="flex flex-wrap items-center gap-x-2.5 gap-y-0.5 text-xs text-[var(--text-tertiary)] mt-0.5">
                            <span>{doc.category_name || "未分类"}</span>
                            <span className="tabular-nums">{formatBytes(doc.file_size)}</span>
                            <span className="tabular-nums">{formatDateTime(doc.created_at)}</span>
                            {doc.tags.length > 0 && (
                              <span className="text-[var(--text-secondary)] truncate">
                                {doc.tags.map((t) => `#${t.name}`).join(" ")}
                              </span>
                            )}
                          </div>
                        </div>

                        {/* Index status & quick download */}
                        <div className="hidden sm:flex items-center gap-3 shrink-0">
                          <span
                            className={cn(
                              "text-[11px] px-2 py-0.5 rounded-md font-medium",
                              st.tone === "ready" &&
                                "bg-[var(--status-ready-bg)] text-[var(--status-ready)]",
                              st.tone === "pending" &&
                                "bg-[var(--status-pending-bg)] text-[var(--status-pending)]",
                              st.tone === "error" &&
                                "bg-[var(--status-error-bg)] text-[var(--status-error)]",
                            )}
                          >
                            {st.label}
                          </span>
                          <a
                            href={`/api/documents/${doc.id}/download`}
                            draggable={false}
                            onClick={(e) => e.stopPropagation()}
                            title="下载原文件"
                            className="h-8 w-8 rounded-md flex items-center justify-center text-[var(--text-secondary)] hover:bg-[var(--bg-subtle)] hover:text-[var(--text-primary)]"
                          >
                            <Download className="h-4 w-4" />
                          </a>
                        </div>
                      </div>
                    );
                  })}
                </div>
              ) : displayMode === "cards" ? (
                <div className="p-4 sm:p-5 grid grid-cols-1 sm:grid-cols-2 xl:grid-cols-3 gap-3.5">
                  {displayedItems.map((doc) => {
                    const selected = selectedDocId === doc.id;
                    const st = indexStatusInfo(doc.index_status);
                    const snippet = "snippet" in doc ? doc.snippet : doc.ai_summary;
                    return (
                      <div
                        key={doc.id}
                        draggable
                        onDragStart={(e) => handleDocDragStart(e, doc.id)}
                        onDragEnd={handleDocDragEnd}
                        onClick={() => setSelectedDocId(doc.id)}
                        className={cn(
                          "rounded-xl border p-3.5 flex flex-col justify-between gap-3 cursor-pointer bg-[var(--bg-surface)]",
                          selected
                            ? "border-[var(--accent)] bg-[var(--accent-tint)]/40"
                            : "border-[var(--border-rule)] hover:border-[var(--border-strong)]",
                        )}
                      >
                        <div className="flex items-start gap-3">
                          {doc.has_thumbnail ? (
                            <img
                              src={`/api/documents/${doc.id}/thumbnail`}
                              alt=""
                              loading="lazy"
                              draggable={false}
                              className="h-12 w-12 rounded-lg object-cover border border-[var(--border-rule)] shrink-0"
                            />
                          ) : (
                            <div className="h-12 w-12 rounded-lg bg-[var(--bg-canvas)] border border-[var(--border-rule)] flex items-center justify-center shrink-0">
                              <FileTypeIcon kind={doc.file_kind} className="h-5 w-5" />
                            </div>
                          )}
                          <div className="min-w-0 flex-1">
                            <div className="font-medium text-sm line-clamp-2 leading-snug">
                              {doc.title}
                            </div>
                            <div className="text-xs text-[var(--text-tertiary)] mt-1 tabular-nums">
                              {fileKindLabel(doc.file_kind)} · {formatBytes(doc.file_size)}
                            </div>
                          </div>
                        </div>

                        {snippet && (
                          <p className="text-xs text-[var(--text-secondary)] line-clamp-2 leading-relaxed">
                            {snippet}
                          </p>
                        )}

                        <div className="flex items-center justify-between pt-2 border-t border-[var(--border-rule)] text-xs text-[var(--text-tertiary)]">
                          <span className="truncate">{doc.category_name || "未分类"}</span>
                          <span
                            className={cn(
                              "shrink-0 font-medium",
                              st.tone === "ready" && "text-[var(--status-ready)]",
                              st.tone === "pending" && "text-[var(--status-pending)]",
                              st.tone === "error" && "text-[var(--status-error)]",
                            )}
                          >
                            {st.label}
                          </span>
                        </div>
                      </div>
                    );
                  })}
                </div>
              ) : (
                /* Gallery View */
                <div className="p-4 sm:p-5 grid grid-cols-2 sm:grid-cols-3 md:grid-cols-4 xl:grid-cols-5 gap-3">
                  {displayedItems.map((doc) => {
                    const selected = selectedDocId === doc.id;
                    return (
                      <div
                        key={doc.id}
                        draggable
                        onDragStart={(e) => handleDocDragStart(e, doc.id)}
                        onDragEnd={handleDocDragEnd}
                        onClick={() => setSelectedDocId(doc.id)}
                        className={cn(
                          "group rounded-xl overflow-hidden border cursor-pointer bg-[var(--bg-canvas)]",
                          selected
                            ? "border-[var(--accent)] ring-2 ring-[var(--accent)]/30"
                            : "border-[var(--border-rule)] hover:border-[var(--border-strong)]",
                        )}
                      >
                        <div className="aspect-square bg-[var(--bg-subtle)] flex items-center justify-center overflow-hidden">
                          {doc.has_thumbnail ? (
                            <img
                              src={`/api/documents/${doc.id}/thumbnail`}
                              alt={doc.title}
                              loading="lazy"
                              draggable={false}
                              className="h-full w-full object-cover group-hover:scale-[1.03] transition-transform duration-200"
                            />
                          ) : doc.file_kind === "image" ? (
                            <img
                              src={`/api/documents/${doc.id}/content`}
                              alt={doc.title}
                              loading="lazy"
                              draggable={false}
                              className="h-full w-full object-cover"
                            />
                          ) : (
                            <div className="flex flex-col items-center gap-1.5 text-[var(--text-secondary)]">
                              <FileTypeIcon kind={doc.file_kind} className="h-8 w-8" />
                              <span className="font-mono text-xs uppercase">
                                {doc.extension || "FILE"}
                              </span>
                            </div>
                          )}
                        </div>
                        <div className="p-2.5 bg-[var(--bg-surface)]">
                          <div className="text-xs font-medium truncate">{doc.title}</div>
                          <div className="text-[11px] text-[var(--text-tertiary)] tabular-nums mt-0.5 flex justify-between">
                            <span>{formatBytes(doc.file_size)}</span>
                            <span>{formatDateTime(doc.created_at)}</span>
                          </div>
                        </div>
                      </div>
                    );
                  })}
                </div>
              )}
            </div>

            {/* Pagination bar for both listing & search */}
            {totalDocs > PAGE_SIZE && (() => {
              const totalPages = Math.max(1, Math.ceil(totalDocs / PAGE_SIZE));
              const goPage = (next: number) => {
                const clamped = Math.max(1, Math.min(totalPages, next));
                setPage(clamped);
                listScrollRef.current?.scrollTo({ top: 0, behavior: "smooth" });
              };
              return (
                <div className="px-4 sm:px-5 py-2.5 border-t border-[var(--border-rule)] bg-[var(--bg-surface)] flex items-center justify-between gap-3 text-xs shrink-0">
                  <span className="text-[var(--text-secondary)] tabular-nums">
                    第 {page} / {totalPages} 页 · 共 {totalDocs} 项
                  </span>
                  <div className="flex items-center gap-1.5">
                    <button
                      type="button"
                      disabled={page <= 1 || loadingDocs}
                      onClick={() => goPage(page - 1)}
                      className="h-8 px-2.5 rounded-md border border-[var(--border-rule)] bg-[var(--bg-canvas)] hover:bg-[var(--bg-hover)] disabled:opacity-45 inline-flex items-center gap-1 cursor-pointer disabled:cursor-not-allowed"
                    >
                      <ChevronLeft className="h-3.5 w-3.5" />
                      上一页
                    </button>
                    <button
                      type="button"
                      disabled={page >= totalPages || loadingDocs}
                      onClick={() => goPage(page + 1)}
                      className="h-8 px-2.5 rounded-md border border-[var(--border-rule)] bg-[var(--bg-canvas)] hover:bg-[var(--bg-hover)] disabled:opacity-45 inline-flex items-center gap-1 cursor-pointer disabled:cursor-not-allowed"
                    >
                      下一页
                      <ChevronRight className="h-3.5 w-3.5" />
                    </button>
                  </div>
                </div>
              );
            })()}
          </>
        )}

        {/* Drag-and-Drop Overlay */}
        {draggingFiles && (
          <div
            className="absolute inset-3 z-30 rounded-xl border-2 border-dashed border-[var(--accent)] bg-[var(--accent-tint)]/90 flex flex-col items-center justify-center text-center p-6 pointer-events-none"
          >
            <Upload className="h-10 w-10 text-[var(--accent)] mb-2" />
            <div className="text-base font-semibold text-[var(--accent)]">
              释放鼠标立即上传到「{activeCategoryName}」
            </div>
            <div className="text-xs text-[var(--text-secondary)] mt-1">
              支持任意类型文档、图片、压缩包与二进制文件
            </div>
          </div>
        )}

        {/* Upload Progress Tray */}
        {uploadState && (
          <div className="fixed bottom-4 right-4 z-50 w-72 rounded-xl border border-[var(--border-rule)] bg-[var(--bg-surface)] p-3.5 shadow-lg space-y-2">
            <div className="flex items-center justify-between text-xs">
              <span className="font-medium">正在上传 {uploadState.count} 个文件...</span>
              <span className="font-mono tabular-nums text-[var(--accent)]">
                {uploadState.percent}%
              </span>
            </div>
            <div className="h-1.5 w-full rounded-full bg-[var(--bg-subtle)] overflow-hidden">
              <div
                className="h-full bg-[var(--accent)] transition-transform duration-150 origin-left"
                style={{ transform: `scaleX(${uploadState.percent / 100})` }}
              />
            </div>
            <div className="flex justify-end">
              <button
                type="button"
                onClick={() => uploadState.handle.abort()}
                className="text-xs text-[var(--text-secondary)] hover:text-[var(--status-error)] cursor-pointer"
              >
                取消上传
              </button>
            </div>
          </div>
        )}
      </main>

      {/* Right Document Preview & Inspector Rail */}
      <DocumentInspector
        documentId={selectedDocId}
        allTags={tags}
        onClose={() => setSelectedDocId(null)}
        onUpdated={() => {
          void refreshDocuments();
          void refreshMeta();
        }}
        onDeleted={(id) => {
          if (selectedDocId === id) setSelectedDocId(null);
          void refreshDocuments();
          void refreshMeta();
        }}
        onCreateTag={handleCreateTag}
        onNotify={notify}
      />

      {/* Non-blocking Toast */}
      {toast && (
        <div
          role="status"
          className={cn(
            "fixed bottom-4 left-1/2 -translate-x-1/2 z-50 px-4 py-2.5 rounded-lg shadow-lg text-sm font-medium border",
            toast.tone === "success"
              ? "bg-[var(--text-primary)] text-[var(--bg-surface)] border-transparent"
              : "bg-[var(--status-error)] text-white border-transparent",
          )}
        >
          {toast.msg}
        </div>
      )}
    </div>
  );
}
