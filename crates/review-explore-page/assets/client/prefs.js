/** @param {string} key */
export function readFlag(key) {
  try {
    return localStorage.getItem(key) === 'on';
  } catch {
    return false;
  }
}

/**
 * @param {string} key
 * @param {boolean} on
 */
export function writeFlag(key, on) {
  try {
    localStorage.setItem(key, on ? 'on' : 'off');
  } catch {
  }
}

/** @param {string} key */
export function forgetFlag(key) {
  try {
    localStorage.removeItem(key);
  } catch {
  }
}
