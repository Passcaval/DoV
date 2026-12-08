import { useEffect, useState, type FormEvent } from "react";
import {
  CheckCircle2,
  Cpu,
  Database,
  KeyRound,
  LogOut,
  RefreshCw,
  Shield,
  XCircle,
} from "lucide-react";
import { api } from "../api/client";
import type { AiSettingsView, SessionInfo, TestAiResponse, VaultStats } from "../types";
import { cn, formatBytes, formatDateTime } from "../lib/format";

interface SettingsPanelProps {
  stats: VaultStats | null;
  onRefreshStats: () => void;
  onNotify: (msg: string, tone?: "success" | "error") => void;
}

const AI_PRESETS = [
  {
    label: "硅基流动 SiliconFlow（DeepSeek-V3 推荐）",
    base_url: "https://api.siliconflow.cn/v1",
    chat_model: "deepseek-ai/DeepSeek-V3",
    embedding_model: "BAAI/bge-m3",
    vision_model: "Qwen/Qwen3-VL-8B-Instruct",
  },
  {
    label: "阿里云百炼 DashScope",
    base_url: "https://dashscope.aliyuncs.com/compatible-mode/v1",
    chat_model: "qwen-plus",
    embedding_model: "text-embedding-v3",
    vision_model: "qwen-vl-plus",
  },
  {
    label: "OpenAI 官方",
    base_url: "https://api.openai.com/v1",
    chat_model: "gpt-4o-mini",
    embedding_model: "text-embedding-3-small",
    vision_model: "gpt-4o-mini",
  },
  {
    label: "DeepSeek 官方 API（对话/摘要/问答）",
    base_url: "https://api.deepseek.com/v1",
    chat_model: "deepseek-chat",
    embedding_model: "",
    vision_model: "",
  },
];

export function SettingsPanel({ stats, onRefreshStats, onNotify }: SettingsPanelProps) {
  const [tab, setTab] = useState<"ai" | "security" | "storage">("ai");

  // AI settings state
  const [aiView, setAiView] = useState<AiSettingsView | null>(null);
  const [baseUrl, setBaseUrl] = useState("");
  const [apiKeyInput, setApiKeyInput] = useState("");
  const [chatModel, setChatModel] = useState("");
  const [embeddingModel, setEmbeddingModel] = useState("");
  const [visionModel, setVisionModel] = useState("");
  const [enableVision, setEnableVision] = useState(true);
  const [enableAutoSummary, setEnableAutoSummary] = useState(true);
  const [savingAi, setSavingAi] = useState(false);
  const [testingAi, setTestingAi] = useState(false);
  const [testResult, setTestResult] = useState<TestAiResponse | null>(null);

  // Security state
  const [currentPassword, setCurrentPassword] = useState("");
  const [newPassword, setNewPassword] = useState("");
  const [confirmPassword, setConfirmPassword] = useState("");
  const [savingPassword, setSavingPassword] = useState(false);
  const [sessions, setSessions] = useState<SessionInfo[]>([]);
  const [reindexingAll, setReindexingAll] = useState(false);

  useEffect(() => {
    api
      .getAiSettings()
      .then((cfg) => {
        setAiView(cfg);
        setBaseUrl(cfg.base_url);
        setChatModel(cfg.chat_model);
        setEmbeddingModel(cfg.embedding_model);
        setVisionModel(cfg.vision_model);
        setEnableVision(cfg.enable_vision);
        setEnableAutoSummary(cfg.enable_auto_summary);
      })
      .catch(() => {});

    api
      .listSessions()
      .then(setSessions)
      .catch(() => {});
  }, []);

  const handleSaveAi = async (e: FormEvent) => {
    e.preventDefault();
    setSavingAi(true);
    setTestResult(null);
    try {
      const updated = await api.updateAiSettings({
        base_url: baseUrl.trim(),
        api_key: apiKeyInput.trim() ? apiKeyInput.trim() : undefined,
        chat_model: chatModel.trim(),
        embedding_model: embeddingModel.trim(),
        vision_model: visionModel.trim(),
        enable_vision: enableVision,
        enable_auto_summary: enableAutoSummary,
      });
      setAiView(updated);
      setApiKeyInput("");
      onRefreshStats();
      onNotify("AI 接口配置已加密保存", "success");
    } catch (err) {
      onNotify(err instanceof Error ? err.message : "保存失败", "error");
    } finally {
      setSavingAi(false);
    }
  };

  const handleTestAi = async () => {
    setTestingAi(true);
    setTestResult(null);
    try {
      const res = await api.testAiSettings({
        base_url: baseUrl.trim(),
        api_key: apiKeyInput.trim() || undefined,
        chat_model: chatModel.trim(),
        embedding_model: embeddingModel.trim(),
      });
      setTestResult(res);
    } catch (err) {
      onNotify(err instanceof Error ? err.message : "连通性测试失败", "error");
    } finally {
      setTestingAi(false);
    }
  };

  const handleChangePassword = async (e: FormEvent) => {
    e.preventDefault();
    if (newPassword.trim().length < 6) {
      onNotify("新密码长度至少 6 位", "error");
      return;
    }
    if (newPassword !== confirmPassword) {
      onNotify("两次输入的新密码不一致", "error");
      return;
    }
    setSavingPassword(true);
    try {
      await api.changePassword(currentPassword, newPassword);
      setCurrentPassword("");
      setNewPassword("");
      setConfirmPassword("");
      const nextSessions = await api.listSessions();
      setSessions(nextSessions);
      onNotify("访问密码已更新，其他设备会话已自动注销", "success");
    } catch (err) {
      onNotify(err instanceof Error ? err.message : "密码修改失败", "error");
    } finally {
      setSavingPassword(false);
    }
  };

  const handleRevokeSession = async (id: string) => {
    try {
      await api.revokeSession(id);
      setSessions((prev) => prev.filter((s) => s.id !== id));
      onNotify("会话已注销", "success");
    } catch (err) {
      onNotify(err instanceof Error ? err.message : "注销失败", "error");
    }
  };

  const handleReindexAll = async () => {
    if (!window.confirm("确定对全库所有文档与图片重新执行解析和向量化吗？")) return;
    setReindexingAll(true);
    try {
      const res = await api.reindexAll();
      onRefreshStats();
      onNotify(`已将 ${res.queued} 篇文档加入后台重建队列`, "success");
    } catch (err) {
      onNotify(err instanceof Error ? err.message : "触发重建失败", "error");
    } finally {
      setReindexingAll(false);
    }
  };

  return (
    <div className="h-full overflow-y-auto bg-[var(--bg-surface)]">
      <div className="max-w-3xl mx-auto p-5 sm:p-8 space-y-6">
        <div className="flex flex-wrap items-center justify-between gap-3 border-b border-[var(--border-rule)] pb-4">
          <div>
            <h2 className="text-lg font-semibold tracking-tight">系统设置与运维</h2>
            <p className="text-xs text-[var(--text-secondary)] mt-0.5">
              配置外部 OpenAI 兼容 AI 接口、管理访问密码与索引队列
            </p>
          </div>

          <div className="inline-flex rounded-lg bg-[var(--bg-subtle)] p-1 text-xs">
            {[
              { id: "ai", label: "AI 模型配置", icon: Cpu },
              { id: "security", label: "密码与会话", icon: Shield },
              { id: "storage", label: "存储与索引", icon: Database },
            ].map((item) => {
              const Icon = item.icon;
              return (
                <button
                  key={item.id}
                  type="button"
                  onClick={() => setTab(item.id as "ai" | "security" | "storage")}
                  className={cn(
                    "h-8 px-3 rounded-md inline-flex items-center gap-1.5 font-medium cursor-pointer",
                    tab === item.id
                      ? "bg-[var(--bg-surface)] text-[var(--text-primary)] shadow-xs"
                      : "text-[var(--text-secondary)] hover:text-[var(--text-primary)]",
                  )}
                >
                  <Icon className="h-3.5 w-3.5" />
                  {item.label}
                </button>
              );
            })}
          </div>
        </div>

        {tab === "ai" && (
          <form onSubmit={handleSaveAi} className="space-y-5">
            <div>
              <div className="text-xs font-medium text-[var(--text-secondary)] mb-2">
                快速填充常用服务商预设
              </div>
              <div className="flex flex-wrap gap-2">
                {AI_PRESETS.map((preset) => (
                  <button
                    key={preset.label}
                    type="button"
                    onClick={() => {
                      setBaseUrl(preset.base_url);
                      setChatModel(preset.chat_model);
                      setEmbeddingModel(preset.embedding_model);
                      setVisionModel(preset.vision_model);
                      setEnableVision(Boolean(preset.vision_model));
                    }}
                    className="h-8 px-3 rounded-md border border-[var(--border-rule)] bg-[var(--bg-canvas)] hover:border-[var(--accent)] text-xs text-[var(--text-primary)] cursor-pointer"
                  >
                    {preset.label}
                  </button>
                ))}
              </div>
            </div>

            <div className="grid grid-cols-1 sm:grid-cols-2 gap-4">
              <div className="sm:col-span-2">
                <label className="block text-xs font-medium text-[var(--text-secondary)] mb-1">
                  API Base URL（OpenAI 兼容接口）
                </label>
                <input
                  type="url"
                  value={baseUrl}
                  onChange={(e) => setBaseUrl(e.target.value)}
                  placeholder="https://api.siliconflow.cn/v1"
                  className="w-full h-10 rounded-lg border border-[var(--border-strong)] bg-[var(--bg-surface)] px-3 text-sm font-mono"
                />
              </div>

              <div className="sm:col-span-2">
                <div className="flex items-center justify-between mb-1">
                  <label className="text-xs font-medium text-[var(--text-secondary)]">
                    API Key（AES-256-GCM 加密落盘）
                  </label>
                  {aiView?.has_api_key && (
                    <span className="text-xs font-mono text-[var(--status-ready)]">
                      已保存：{aiView.api_key_masked}
                    </span>
                  )}
                </div>
                <input
                  type="password"
                  value={apiKeyInput}
                  onChange={(e) => setApiKeyInput(e.target.value)}
                  placeholder={aiView?.has_api_key ? "留空保持现有 Key 不变，输入新值即覆盖" : "输入 sk-..."}
                  className="w-full h-10 rounded-lg border border-[var(--border-strong)] bg-[var(--bg-surface)] px-3 text-sm font-mono"
                />
              </div>

              <div>
                <label className="block text-xs font-medium text-[var(--text-secondary)] mb-1">
                  对话与摘要模型（Chat）
                </label>
                <input
                  type="text"
                  value={chatModel}
                  onChange={(e) => setChatModel(e.target.value)}
                  placeholder="deepseek-ai/DeepSeek-V3"
                  className="w-full h-10 rounded-lg border border-[var(--border-strong)] bg-[var(--bg-surface)] px-3 text-sm font-mono"
                />
              </div>

              <div>
                <label className="block text-xs font-medium text-[var(--text-secondary)] mb-1">
                  向量化模型（Embedding）
                </label>
                <input
                  type="text"
                  value={embeddingModel}
                  onChange={(e) => setEmbeddingModel(e.target.value)}
                  placeholder="BAAI/bge-m3"
                  className="w-full h-10 rounded-lg border border-[var(--border-strong)] bg-[var(--bg-surface)] px-3 text-sm font-mono"
                />
              </div>

              <div className="sm:col-span-2">
                <label className="block text-xs font-medium text-[var(--text-secondary)] mb-1">
                  视觉理解模型（Vision，用于图片内容描述与 OCR 搜图）
                </label>
                <input
                  type="text"
                  value={visionModel}
                  onChange={(e) => setVisionModel(e.target.value)}
                  placeholder="Qwen/Qwen3-VL-8B-Instruct"
                  className="w-full h-10 rounded-lg border border-[var(--border-strong)] bg-[var(--bg-surface)] px-3 text-sm font-mono"
                />
              </div>
            </div>

            <div className="space-y-2.5 pt-2 border-t border-[var(--border-rule)]">
              <label className="flex items-center justify-between gap-4 py-1 cursor-pointer">
                <div>
                  <div className="text-sm font-medium">启用图片多模态视觉理解</div>
                  <div className="text-xs text-[var(--text-secondary)]">
                    上传图片时自动调用一次视觉模型生成画面描述与 OCR 文字，支持自然语言搜图
                  </div>
                </div>
                <input
                  type="checkbox"
                  checked={enableVision}
                  onChange={(e) => setEnableVision(e.target.checked)}
                  className="h-4 w-4 accent-[var(--accent)]"
                />
              </label>

              <label className="flex items-center justify-between gap-4 py-1 cursor-pointer">
                <div>
                  <div className="text-sm font-medium">上传后自动生成文档摘要</div>
                  <div className="text-xs text-[var(--text-secondary)]">
                    对提取出文本的文档自动生成 1~2 句话中文摘要，便于快速浏览
                  </div>
                </div>
                <input
                  type="checkbox"
                  checked={enableAutoSummary}
                  onChange={(e) => setEnableAutoSummary(e.target.checked)}
                  className="h-4 w-4 accent-[var(--accent)]"
                />
              </label>
            </div>

            {testResult && (
              <div className="rounded-lg border border-[var(--border-rule)] bg-[var(--bg-canvas)] p-3.5 text-xs space-y-2">
                <div className="flex items-center gap-2">
                  {testResult.chat_ok ? (
                    <CheckCircle2 className="h-4 w-4 text-[var(--status-ready)] shrink-0" />
                  ) : (
                    <XCircle className="h-4 w-4 text-[var(--status-error)] shrink-0" />
                  )}
                  <span className="font-medium">对话模型：</span>
                  <span className="text-[var(--text-secondary)]">{testResult.chat_message}</span>
                </div>
                <div className="flex items-center gap-2">
                  {testResult.embedding_ok ? (
                    <CheckCircle2 className="h-4 w-4 text-[var(--status-ready)] shrink-0" />
                  ) : (
                    <XCircle className="h-4 w-4 text-[var(--status-error)] shrink-0" />
                  )}
                  <span className="font-medium">向量模型：</span>
                  <span className="text-[var(--text-secondary)]">{testResult.embedding_message}</span>
                </div>
              </div>
            )}

            <div className="flex flex-wrap items-center justify-end gap-2.5 pt-2">
              <button
                type="button"
                disabled={testingAi}
                onClick={handleTestAi}
                className="h-9 px-4 rounded-lg border border-[var(--border-strong)] bg-[var(--bg-canvas)] hover:bg-[var(--bg-hover)] text-sm cursor-pointer disabled:opacity-50"
              >
                {testingAi ? "测试中..." : "测试连通性"}
              </button>
              <button
                type="submit"
                disabled={savingAi}
                className="h-9 px-4 rounded-lg bg-[var(--accent)] hover:bg-[var(--accent-hover)] text-white text-sm font-medium cursor-pointer disabled:opacity-50"
              >
                {savingAi ? "保存中..." : "保存 AI 配置"}
              </button>
            </div>
          </form>
        )}

        {tab === "security" && (
          <div className="space-y-8">
            <form onSubmit={handleChangePassword} className="space-y-4 max-w-md">
              <div className="flex items-center gap-2">
                <KeyRound className="h-4 w-4 text-[var(--accent)]" />
                <h3 className="text-sm font-semibold">修改仓库访问密码</h3>
              </div>
              <div>
                <label className="block text-xs font-medium text-[var(--text-secondary)] mb-1">
                  当前密码
                </label>
                <input
                  type="password"
                  value={currentPassword}
                  onChange={(e) => setCurrentPassword(e.target.value)}
                  className="w-full h-9 rounded-lg border border-[var(--border-strong)] bg-[var(--bg-surface)] px-3 text-sm"
                />
              </div>
              <div>
                <label className="block text-xs font-medium text-[var(--text-secondary)] mb-1">
                  新访问密码（至少 6 位）
                </label>
                <input
                  type="password"
                  value={newPassword}
                  onChange={(e) => setNewPassword(e.target.value)}
                  className="w-full h-9 rounded-lg border border-[var(--border-strong)] bg-[var(--bg-surface)] px-3 text-sm"
                />
              </div>
              <div>
                <label className="block text-xs font-medium text-[var(--text-secondary)] mb-1">
                  确认新密码
                </label>
                <input
                  type="password"
                  value={confirmPassword}
                  onChange={(e) => setConfirmPassword(e.target.value)}
                  className="w-full h-9 rounded-lg border border-[var(--border-strong)] bg-[var(--bg-surface)] px-3 text-sm"
                />
              </div>
              <button
                type="submit"
                disabled={savingPassword}
                className="h-9 px-4 rounded-lg bg-[var(--accent)] hover:bg-[var(--accent-hover)] text-white text-sm font-medium cursor-pointer disabled:opacity-50"
              >
                {savingPassword ? "更新中..." : "更新访问密码"}
              </button>
            </form>

            <div className="border-t border-[var(--border-rule)] pt-6 space-y-3">
              <h3 className="text-sm font-semibold">活跃登录会话</h3>
              <div className="divide-y divide-[var(--border-rule)] border border-[var(--border-rule)] rounded-lg overflow-hidden">
                {sessions.map((s) => (
                  <div
                    key={s.id}
                    className="px-3.5 py-2.5 flex items-center justify-between gap-3 bg-[var(--bg-canvas)] text-xs"
                  >
                    <div className="min-w-0">
                      <div className="flex items-center gap-2">
                        <span className="font-mono font-medium">{s.ip_address || "未知 IP"}</span>
                        {s.is_current && (
                          <span className="px-1.5 py-0.5 rounded bg-[var(--status-ready-bg)] text-[var(--status-ready)]">
                            当前设备
                          </span>
                        )}
                      </div>
                      <div className="text-[var(--text-secondary)] truncate mt-0.5">
                        {s.user_agent || "未知浏览器"} · 登录于 {formatDateTime(s.created_at)}
                      </div>
                    </div>
                    {!s.is_current && (
                      <button
                        type="button"
                        onClick={() => handleRevokeSession(s.id)}
                        className="h-7 px-2.5 rounded-md text-[var(--status-error)] hover:bg-[var(--status-error-bg)] inline-flex items-center gap-1 shrink-0 cursor-pointer"
                      >
                        <LogOut className="h-3.5 w-3.5" />
                        注销
                      </button>
                    )}
                  </div>
                ))}
              </div>
            </div>
          </div>
        )}

        {tab === "storage" && (
          <div className="space-y-6">
            <div className="grid grid-cols-2 sm:grid-cols-4 gap-3">
              {[
                { label: "文档总数", value: stats ? String(stats.total_documents) : "—" },
                { label: "逻辑总大小", value: stats ? formatBytes(stats.total_bytes) : "—" },
                {
                  label: "去重后物理占用",
                  value: stats ? formatBytes(stats.unique_blob_bytes) : "—",
                },
                { label: "后台排队任务", value: stats ? String(stats.queued_jobs) : "—" },
              ].map((item) => (
                <div
                  key={item.label}
                  className="p-3.5 rounded-lg border border-[var(--border-rule)] bg-[var(--bg-canvas)]"
                >
                  <div className="text-xs text-[var(--text-secondary)]">{item.label}</div>
                  <div className="text-lg font-semibold tabular-nums mt-1">{item.value}</div>
                </div>
              ))}
            </div>

            <div className="p-4 rounded-lg border border-[var(--border-rule)] bg-[var(--bg-canvas)] space-y-3">
              <div className="text-sm font-medium">AI 索引状态分布</div>
              <div className="grid grid-cols-2 sm:grid-cols-4 gap-3 text-xs">
                <div>
                  <span className="text-[var(--status-ready)] font-medium">AI 已索引：</span>
                  <span className="tabular-nums">{stats?.indexed_ready ?? 0}</span>
                </div>
                <div>
                  <span className="text-[var(--status-pending)] font-medium">仅关键词：</span>
                  <span className="tabular-nums">{stats?.indexed_keyword_only ?? 0}</span>
                </div>
                <div>
                  <span className="text-[var(--text-secondary)] font-medium">排队/解析中：</span>
                  <span className="tabular-nums">{stats?.indexed_pending ?? 0}</span>
                </div>
                <div>
                  <span className="text-[var(--status-error)] font-medium">失败：</span>
                  <span className="tabular-nums">{stats?.indexed_failed ?? 0}</span>
                </div>
              </div>
              <div className="pt-2 border-t border-[var(--border-rule)] flex flex-wrap items-center justify-between gap-3">
                <p className="text-xs text-[var(--text-secondary)]">
                  首次配置或更换 Embedding 模型后，可触发全库重新解析与向量化（后台单并发执行，保护 2GB 服务器内存）。
                </p>
                <button
                  type="button"
                  disabled={reindexingAll}
                  onClick={handleReindexAll}
                  className="h-9 px-3.5 rounded-lg border border-[var(--border-strong)] bg-[var(--bg-surface)] hover:bg-[var(--bg-hover)] text-xs font-medium inline-flex items-center gap-1.5 cursor-pointer disabled:opacity-50"
                >
                  <RefreshCw className={cn("h-3.5 w-3.5", reindexingAll && "animate-spin")} />
                  {reindexingAll ? "排队中..." : "全库重建向量索引"}
                </button>
              </div>
            </div>
          </div>
        )}
      </div>
    </div>
  );
}
