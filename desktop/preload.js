const { contextBridge, ipcRenderer } = require("electron");

contextBridge.exposeInMainWorld("rd", {
  getState: () => ipcRenderer.invoke("get-state"),
  onState: (fn) => ipcRenderer.on("state", (_e, s) => fn(s)),
  share: (on) => ipcRenderer.invoke("share", on),
  autostart: (on) => ipcRenderer.invoke("autostart", on),
  copy: (text) => ipcRenderer.invoke("copy", text),
  setPassword: (pw) => ipcRenderer.invoke("set-password", pw),
  connect: (link, id) => ipcRenderer.invoke("connect", link, id),
  enableService: () => ipcRenderer.invoke("enable-service"),
  openLogs: () => ipcRenderer.invoke("open-logs"),
});
