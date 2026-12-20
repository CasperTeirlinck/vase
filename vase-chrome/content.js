// A content script is a classic script, so the ES modules come in through a dynamic import.
import(chrome.runtime.getURL('page.js'));
