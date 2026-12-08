import { useRef, useState } from "react";
import { ArrowUp, FileText, Settings, Sparkles, Square, Trash2 } from "lucide-react";
import { streamAiChat } from "../api/client";
import type { CategoryItem, RagSource } from "../types";
import { FileTypeIcon } from "./FileTypeIcon";

interface ChatMessage {
  id: string;
  role: "user" | "assistant";
  content: string;
  sources?: RagSource[];
  error?: string;
}

interface AiAssistantPanelProps {
  extensionCategories: CategoryItem[];
  aiConfigured: boolean;
  onSelectDocument: (docId: string) => void;
  onOpenSettings: () => void;
}

export function AiAssistantPanel({
  extensionCategories,
  aiConfigured,
  onSelectDocument,
  onOpenSettings,
}: AiAssistantPanelProps) {
  const [messages, setMessages] = useState<ChatMessage[]>([]);
  const [input, setInput] = useState("");
  const [scopeCategoryId, setScopeCategoryId] = useState<string>("");
  const [streaming, setStreaming] = useState(false);
  const abortRef = useRef<AbortController | null>(null);
  const scrollRef = useRef<HTMLDivElement | null>(null);

  const handleSend = async (e?: React.FormEvent) => {
    e?.preventDefault();
    const q = input.trim();
    if (!q || streaming) return;

    const userMsg: ChatMessage = { id: crypto.randomUUID(), role: "user", content: q };
    const assistantId = crypto.randomUUID();
    const assistantMsg: ChatMessage = {
      id: assistantId,
      role: "assistant",
      content: "",
      sources: [],
    };

    const history = messages
      .filter((m) => !m.error && m.content.trim())
      .map((m) => ({ role: m.role, content: m.content }));

    setMessages((prev) => [...prev, userMsg, assistantMsg]);
    setInput("");
    setStreaming(true);

    const controller = new AbortController();
    abortRef.current = controller;

    try {
      await streamAiChat(
        {
          question: q,
          category_id: scopeCategoryId || null,
          history,
        },
        {
          onSources: (sources) => {
            setMessages((prev) =>
              prev.map((m) => (m.id === assistantId ? { ...m, sources } : m)),
            );
          },
          onDelta: (text) => {
            setMessages((prev) =>
              prev.map((m) => (m.id === assistantId ? { ...m, content: m.content + text } : m)),
            );
            scrollRef.current?.scrollTo({
              top: scrollRef.current.scrollHeight,
              behavior: "auto",
            });
          },
          onError: (errMsg) => {
            setMessages((prev) =>
              prev.map((m) => (m.id === assistantId ? { ...m, error: errMsg } : m)),
            );
          },
          onDone: () => {
            setStreaming(false);
          },
        },
        controller.signal,
      );
    } catch (err) {
      if ((err as Error).name !== "AbortError") {
        setMessages((prev) =>
          prev.map((m) =>
            m.id === assistantId
              ? { ...m, error: err instanceof Error ? err.message : "请求中断" }
              : m,
          ),
        );
      }
      setStreaming(false);
    }
  };

  const handleStop = () => {
    abortRef.current?.abort();
    setStreaming(false);
  };

  return (
    <div className="flex flex-col h-full bg-[var(--bg-surface)]">
      {/* Top bar */}
      <div className="px-5 py-3.5 border-b border-[var(--border-rule)] flex flex-wrap items-center justify-between gap-3">
        <div className="flex items-center gap-2">
          <Sparkles className="h-4 w-4 text-[var(--accent)]" />
          <h2 className="text-base font-semibold tracking-tight">AI 知识库问答检索</h2>
        </div>

        <div className="flex items-center gap-2">
          <label className="text-xs text-[var(--text-secondary)]">检索范围</label>
          <select
            value={scopeCategoryId}
            onChange={(e) => setScopeCategoryId(e.target.value)}
            className="h-8 rounded-md border border-[var(--border-rule)] bg-[var(--bg-canvas)] px-2.5 text-xs"
          >
            <option value="">全库文档与图片</option>
            {extensionCategories.map((c) => (
              <option key={c.id} value={c.id}>
                {c.name}
              </option>
            ))}
          </select>
          {messages.length > 0 && (
            <button
              type="button"
              onClick={() => setMessages([])}
              className="h-8 px-2.5 rounded-md text-xs text-[var(--text-secondary)] hover:bg-[var(--bg-hover)] inline-flex items-center gap-1"
            >
              <Trash2 className="h-3.5 w-3.5" />
              清空
            </button>
          )}
        </div>
      </div>

      {!aiConfigured && (
        <div className="mx-5 mt-4 rounded-lg border border-[var(--status-pending)]/30 bg-[var(--status-pending-bg)] p-3.5 flex flex-wrap items-center justify-between gap-3 text-sm">
          <span className="text-[var(--status-pending)]">
            尚未配置外部 OpenAI 兼容 API Key，无法发起 AI 问答。配置后即可开启语义检索与问答。
          </span>
          <button
            type="button"
            onClick={onOpenSettings}
            className="h-8 px-3 rounded-md bg-[var(--bg-surface)] border border-[var(--border-rule)] text-xs font-medium text-[var(--text-primary)] inline-flex items-center gap-1.5 hover:bg-[var(--bg-hover)] cursor-pointer"
          >
            <Settings className="h-3.5 w-3.5" />
            前往配置 AI API
          </button>
        </div>
      )}

      {/* Message stream */}
      <div ref={scrollRef} className="flex-1 overflow-y-auto px-5 py-6 space-y-6">
        {messages.length === 0 ? (
          <div className="max-w-xl mx-auto py-12 text-center space-y-4">
            <div className="h-12 w-12 rounded-xl bg-[var(--accent-tint)] text-[var(--accent)] flex items-center justify-center mx-auto">
              <Sparkles className="h-6 w-6" />
            </div>
            <div>
              <h3 className="text-base font-semibold">基于你上传的文档与图片进行问答</h3>
              <p className="text-sm text-[var(--text-secondary)] mt-1.5 leading-relaxed">
                系统会先通过向量与关键词混合检索相关文档片段，再结合原文生成带引用编号的回答。点击下方引用卡片可直接打开对应原文件预览。
              </p>
            </div>
            <div className="grid grid-cols-1 sm:grid-cols-2 gap-2.5 pt-2 text-left">
              {[
                "帮我找出最近上传的报销或发票相关文档",
                "总结当前分类下所有文档的核心要点",
                "查找包含架构设计或服务器配置信息的资料",
                "有哪些图片中提到了日期或金额信息？",
              ].map((prompt) => (
                <button
                  key={prompt}
                  type="button"
                  onClick={() => setInput(prompt)}
                  className="p-3 rounded-lg border border-[var(--border-rule)] bg-[var(--bg-canvas)] hover:border-[var(--accent)] text-xs text-[var(--text-primary)] text-left leading-relaxed cursor-pointer"
                >
                  {prompt}
                </button>
              ))}
            </div>
          </div>
        ) : (
          <div className="max-w-3xl mx-auto space-y-6">
            {messages.map((msg) => (
              <div key={msg.id} className={msg.role === "user" ? "flex justify-end" : ""}>
                {msg.role === "user" ? (
                  <div className="max-w-[85%] rounded-xl bg-[var(--accent)] text-white px-4 py-2.5 text-sm leading-relaxed">
                    {msg.content}
                  </div>
                ) : (
                  <div className="space-y-3">
                    {msg.error ? (
                      <div className="rounded-lg border border-[var(--status-error)]/30 bg-[var(--status-error-bg)] px-4 py-3 text-sm text-[var(--status-error)]">
                        {msg.error}
                      </div>
                    ) : (
                      <div className="text-[15px] leading-relaxed text-[var(--text-primary)] whitespace-pre-wrap max-w-[65ch]">
                        {msg.content || (streaming ? "正在检索文档并组织回答..." : "")}
                      </div>
                    )}

                    {msg.sources && msg.sources.length > 0 && (
                      <div className="pt-2 border-t border-[var(--border-rule)]">
                        <div className="text-xs font-medium text-[var(--text-secondary)] mb-2 flex items-center gap-1.5">
                          <FileText className="h-3.5 w-3.5" />
                          引用来源（点击查看原文件）
                        </div>
                        <div className="grid grid-cols-1 sm:grid-cols-2 gap-2">
                          {msg.sources.map((src) => (
                            <button
                              key={`${msg.id}-${src.index}`}
                              type="button"
                              onClick={() => onSelectDocument(src.document_id)}
                              className="p-2.5 rounded-lg border border-[var(--border-rule)] bg-[var(--bg-canvas)] hover:border-[var(--accent)] text-left cursor-pointer"
                            >
                              <div className="flex items-center gap-1.5 text-xs font-medium text-[var(--text-primary)]">
                                <span className="font-mono text-[var(--accent)]">[{src.index}]</span>
                                <FileTypeIcon kind={src.file_kind} className="h-3.5 w-3.5 shrink-0" />
                                <span className="truncate">{src.title}</span>
                              </div>
                              <p className="mt-1 text-xs text-[var(--text-secondary)] line-clamp-2">
                                {src.snippet}
                              </p>
                            </button>
                          ))}
                        </div>
                      </div>
                    )}
                  </div>
                )}
              </div>
            ))}
          </div>
        )}
      </div>

      {/* Composer */}
      <form
        onSubmit={handleSend}
        className="p-4 border-t border-[var(--border-rule)] bg-[var(--bg-surface)]"
      >
        <div className="max-w-3xl mx-auto flex items-end gap-2">
          <textarea
            rows={2}
            value={input}
            onChange={(e) => setInput(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Enter" && !e.shiftKey) {
                e.preventDefault();
                void handleSend();
              }
            }}
            placeholder="输入自然语言问题，按 Enter 发送（Shift + Enter 换行）..."
            className="flex-1 rounded-xl border border-[var(--border-strong)] bg-[var(--bg-canvas)] px-3.5 py-2.5 text-sm resize-none"
          />
          {streaming ? (
            <button
              type="button"
              onClick={handleStop}
              className="h-11 px-4 rounded-xl bg-[var(--status-error)] text-white text-sm font-medium inline-flex items-center gap-1.5 shrink-0 cursor-pointer"
            >
              <Square className="h-4 w-4" />
              停止
            </button>
          ) : (
            <button
              type="submit"
              disabled={!input.trim()}
              className="h-11 px-4 rounded-xl bg-[var(--accent)] hover:bg-[var(--accent-hover)] disabled:opacity-50 text-white text-sm font-medium inline-flex items-center gap-1.5 shrink-0 cursor-pointer"
            >
              <ArrowUp className="h-4 w-4" />
              发送
            </button>
          )}
        </div>
      </form>
    </div>
  );
}
