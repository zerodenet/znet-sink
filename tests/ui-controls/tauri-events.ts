export async function listen<T>(name: string, callback: (event: {payload:T}) => void) {
  const handler = (event: Event) => callback({payload:(event as CustomEvent<T>).detail});
  window.addEventListener(name,handler);
  return () => window.removeEventListener(name,handler);
}

export async function emit<T>(name: string, payload?: T) {
  window.dispatchEvent(new CustomEvent(name, {detail: payload}));
}
export async function emitTo<T>(_target: string, name: string, payload?: T) {
  await emit(name, payload);
}
