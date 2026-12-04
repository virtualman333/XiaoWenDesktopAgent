/**
 * 渲染层 JS 检查（checkJs）的环境声明 —— 只补「平台形状」，不描述业务。
 *
 * window.xw 是 preload.js 通过 contextBridge 挂上来的 IPC 桥：方法全集由
 * preload.js 单方面决定，渲染层这边声明成 any 即可（阶段 2 建 ipc-contract.ts
 * 之后，这里会换成引用契约的真类型）。
 *
 * Error 上挂自定义标记（aborted / disabled 等）是这套代码里「错误分类」的
 * 惯用法，checkJs 需要显式放行。
 */
declare global {
  interface Window {
    xw: any;
    // Chromium 私有 API：系统语音识别（web Speech）与旧版音频上下文
    SpeechRecognition?: any;
    webkitSpeechRecognition?: any;
    webkitAudioContext?: typeof AudioContext;
  }
  interface Error {
    aborted?: boolean;
    disabled?: boolean;
    status?: number;
  }
}

export {};
