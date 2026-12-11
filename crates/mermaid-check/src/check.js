mermaid.initialize({ startOnLoad: false, securityLevel: 'strict' });

globalThis.checkDiagram = async (source) => {
  try {
    await mermaid.parse(source);
    return null;
  } catch (error) {
    return error instanceof Error ? error.message : String(error);
  }
};
