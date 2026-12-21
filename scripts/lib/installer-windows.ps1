# For test-hooks-lifecycle.ps1: an NSIS window's buttons, and a script run in a WebView2 page.

Add-Type -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
using System.Text;

/// By control id, class and style, never by text, so the installer's language does not matter.
public static class InstallerWindows {
  delegate bool EnumProc(IntPtr hwnd, IntPtr arg);
  [DllImport("user32.dll")] static extern bool EnumWindows(EnumProc proc, IntPtr arg);
  [DllImport("user32.dll")] static extern bool EnumChildWindows(IntPtr parent, EnumProc proc, IntPtr arg);
  [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr hwnd, out uint pid);
  [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr hwnd);
  [DllImport("user32.dll")] static extern bool IsWindowEnabled(IntPtr hwnd);
  [DllImport("user32.dll")] static extern IntPtr GetDlgItem(IntPtr hwnd, int id);
  [DllImport("user32.dll")] static extern IntPtr GetWindow(IntPtr hwnd, uint which);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetClassNameW(IntPtr hwnd, StringBuilder text, int max);
  [DllImport("user32.dll")] static extern int GetWindowLongW(IntPtr hwnd, int index);
  [DllImport("user32.dll")] static extern IntPtr SendMessageW(IntPtr hwnd, uint msg, IntPtr w, IntPtr l);
  [DllImport("user32.dll")] static extern bool PostMessageW(IntPtr hwnd, uint msg, IntPtr w, IntPtr l);
  const uint GW_OWNER = 4, BM_GETCHECK = 0xF0, BM_SETCHECK = 0xF1, WM_COMMAND = 0x111;

  static string Class(IntPtr hwnd) {
    var text = new StringBuilder(64);
    GetClassNameW(hwnd, text, text.Capacity);
    return text.ToString();
  }

  /// The process's visible dialogs: the wizard has no owner that is one of them, a message box is owned by the wizard.
  static IntPtr Dialog(int pid, bool messageBox) {
    var found = IntPtr.Zero;
    EnumWindows((hwnd, _) => {
      uint owner;
      GetWindowThreadProcessId(hwnd, out owner);
      if (owner != pid || !IsWindowVisible(hwnd) || Class(hwnd) != "#32770") return true;
      var parent = GetWindow(hwnd, GW_OWNER);
      if ((parent != IntPtr.Zero && Class(parent) == "#32770") != messageBox) return true;
      found = hwnd;
      return false;
    }, IntPtr.Zero);
    return found;
  }

  static bool Press(IntPtr dialog, int id) {
    var button = dialog == IntPtr.Zero ? IntPtr.Zero : GetDlgItem(dialog, id);
    // The click's own message, which needs no focus. Posted: it may open a message box, which a sent one would wait for.
    return button != IntPtr.Zero && IsWindowVisible(button) && IsWindowEnabled(button) && PostMessageW(dialog, WM_COMMAND, (IntPtr)id, button);
  }

  /// Presses a button of the wizard (1: next or uninstall, 2: cancel).
  public static bool Click(int pid, int id) { return Press(Dialog(pid, false), id); }

  public static bool MessageBox(int pid) { return Dialog(pid, true) != IntPtr.Zero; }

  public static bool CancelMessageBox(int pid) { return Press(Dialog(pid, true), 2); }

  /// Ticks the wizard page's only check box.
  public static bool Check(int pid) {
    var box = IntPtr.Zero;
    var wizard = Dialog(pid, false);
    if (wizard == IntPtr.Zero) return false;
    EnumChildWindows(wizard, (hwnd, _) => {
      var kind = GetWindowLongW(hwnd, -16) & 0xF;
      if (Class(hwnd) != "Button" || (kind != 2 && kind != 3) || !IsWindowVisible(hwnd)) return true;
      box = hwnd;
      return false;
    }, IntPtr.Zero);
    if (box == IntPtr.Zero) return false;
    SendMessageW(box, BM_SETCHECK, (IntPtr)1, IntPtr.Zero);
    return SendMessageW(box, BM_GETCHECK, IntPtr.Zero, IntPtr.Zero) != IntPtr.Zero;
  }
}
'@

# The value of an expression in a page, promises awaited (Chrome DevTools Protocol).
function Invoke-Page([string]$url, [string]$expression) {
  $socket = [System.Net.WebSockets.ClientWebSocket]::new()
  $stop = [System.Threading.CancellationTokenSource]::new(15000)
  try {
    $socket.ConnectAsync($url, $stop.Token).GetAwaiter().GetResult() | Out-Null
    $request = @{ id = 1; method = 'Runtime.evaluate'; params = @{ expression = $expression; awaitPromise = $true; returnByValue = $true } } | ConvertTo-Json -Depth 5 -Compress
    $bytes = [Text.Encoding]::UTF8.GetBytes($request)
    $socket.SendAsync([ArraySegment[byte]]::new($bytes), 'Text', $true, $stop.Token).GetAwaiter().GetResult() | Out-Null
    $buffer = [byte[]]::new(65536)
    $text = [IO.MemoryStream]::new()
    do {
      $part = $socket.ReceiveAsync([ArraySegment[byte]]::new($buffer), $stop.Token).GetAwaiter().GetResult()
      $text.Write($buffer, 0, $part.Count)
    } until ($part.EndOfMessage)
    $reply = [Text.Encoding]::UTF8.GetString($text.ToArray()) | ConvertFrom-Json
    if ($reply.result.exceptionDetails) { throw "the page threw: $($reply.result.exceptionDetails | ConvertTo-Json -Depth 5 -Compress)" }
    $reply.result.result.value
  } finally {
    $socket.Dispose()
    $stop.Dispose()
  }
}
