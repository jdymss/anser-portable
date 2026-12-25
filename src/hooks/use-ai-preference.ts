import { createContext, useContext } from "react";

// 当前定制版已取消所有 AI 功能，上下文与 Hook 始终返回禁用状态。
export const AiEnabledContext = createContext(false);
export const useAiEnabled = () => useContext(AiEnabledContext);

export function useAiPreference(_demo: boolean) {
  async function change(_enabled: boolean) {
    // AI 功能已禁用，忽略修改请求。
  }

  return { enabled: false, ready: true, saving: false, change };
}
