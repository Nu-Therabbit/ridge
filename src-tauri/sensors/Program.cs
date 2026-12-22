// ridge-sensors.exe: reads the CPU's temperature and power and the board's fans, which Windows gives only to administrators with a
// kernel driver, and publishes them for Ridge (src-tauri/src/system/own.rs), which runs without either.
// Started by a scheduled task as Windows' SYSTEM account. One way only: it takes no arguments, commands or paths, and ends by
// itself when nobody wants readings.

using System;
using System.Collections.Generic;
using System.IO.MemoryMappedFiles;
using System.Security.AccessControl;
using System.Security.Principal;
using System.Text;
using System.Threading;
using LibreHardwareMonitor.Hardware;

static class Program
{
    /// The block Ridge opens read-only.
    const string Block = @"Global\RidgeSensors";
    /// Ridge holds this mutex open while it wants readings.
    const string Wanted = @"Global\RidgeSensorsWanted";
    const int IntervalMs = 1000;
    static readonly TimeSpan Linger = TimeSpan.FromSeconds(10);

    // Header (32 bytes): magic, version, sequence (odd while being written), count, tick count of the reading (8), state, reserved.
    // Entry (88 bytes): device, kind, value (8), label (72 bytes of UTF-16, zero-ended).
    const int Magic = 0x4E455352; // "RSEN"
    const int Version = 1, HeaderSize = 32, EntrySize = 88, LabelBytes = 72, MaxEntries = 64;
    const int StateStarting = 0, StateReading = 1, StateFailed = 3;

    struct Entry { public int Device, Kind; public double Value; public string Label; }

    static int Main()
    {
        // Two of the libraries know the temp folder, and any program can put files into SYSTEM's: one that only administrators can write.
        string temp = System.IO.Path.Combine(AppDomain.CurrentDomain.BaseDirectory, "temp");
        Environment.SetEnvironmentVariable("TMP", temp);
        Environment.SetEnvironmentVariable("TEMP", temp);
        try { System.IO.Directory.CreateDirectory(temp); }
        catch (Exception e) when (e is System.IO.IOException || e is UnauthorizedAccessException) { }
        MemoryMappedFile file;
        try { file = Create(); }
        catch (Exception e) when (e is System.IO.IOException || e is UnauthorizedAccessException) { return 2; } // The name is taken.
        using (file)
        using (var view = file.CreateViewAccessor(0, HeaderSize + MaxEntries * EntrySize))
        {
            view.Write(0, Magic);
            view.Write(4, Version);
            Publish(view, StateStarting, new List<Entry>());
            // Its default is HAWK, a kernel driver the library carries and installs itself. Only PawnIO, which the user installed.
            LibreHardwareMonitor.KernelDriver.HardwareDriver.Kind = LibreHardwareMonitor.KernelDriver.HardwareDriverKind.PawnIo;
            var computer = new Computer { IsCpuEnabled = true, IsMotherboardEnabled = true };
            try
            {
                computer.Open();
                var lastWanted = DateTime.UtcNow;
                while (DateTime.UtcNow - lastWanted < Linger)
                {
                    if (IsWanted()) lastWanted = DateTime.UtcNow;
                    var entries = new List<Entry>();
                    foreach (var hw in computer.Hardware) Collect(hw, hw.HardwareType == HardwareType.Cpu ? 0 : 1, entries);
                    Publish(view, StateReading, entries);
                    Thread.Sleep(IntervalMs);
                }
                return 0;
            }
            catch (Exception)
            {
                Publish(view, StateFailed, new List<Entry>());
                Thread.Sleep(5000); // Long enough for Ridge to see why.
                return 1;
            }
            finally { computer.Close(); }
        }
    }

    /// Readable by whoever is signed in at the PC, writable only by administrators.
    static MemoryMappedFile Create()
    {
        var rights = new MemoryMappedFileSecurity();
        rights.AddAccessRule(new AccessRule<MemoryMappedFileRights>(new SecurityIdentifier(WellKnownSidType.InteractiveSid, null), MemoryMappedFileRights.Read, AccessControlType.Allow));
        rights.AddAccessRule(new AccessRule<MemoryMappedFileRights>(new SecurityIdentifier(WellKnownSidType.LocalSystemSid, null), MemoryMappedFileRights.FullControl, AccessControlType.Allow));
        rights.AddAccessRule(new AccessRule<MemoryMappedFileRights>(new SecurityIdentifier(WellKnownSidType.BuiltinAdministratorsSid, null), MemoryMappedFileRights.FullControl, AccessControlType.Allow));
        return MemoryMappedFile.CreateNew(Block, HeaderSize + MaxEntries * EntrySize, MemoryMappedFileAccess.ReadWrite,
            MemoryMappedFileOptions.None, rights, System.IO.HandleInheritability.None);
    }

    static bool IsWanted()
    {
        try
        {
            if (!Mutex.TryOpenExisting(Wanted, MutexRights.Synchronize, out var m)) return false;
            m.Dispose();
            return true;
        }
        catch (Exception e) when (e is UnauthorizedAccessException || e is System.IO.IOException) { return false; }
    }

    static void Collect(IHardware hw, int device, List<Entry> to)
    {
        hw.Update();
        foreach (var s in hw.Sensors)
        {
            int kind = s.SensorType switch { SensorType.Temperature => 0, SensorType.Power => 1, SensorType.Fan => 2, _ => -1 };
            // The board gives its fans alone, as Ridge reads the other sources.
            if (kind < 0 || (device == 1 && kind != 2) || s.Value is not float v || float.IsNaN(v) || float.IsInfinity(v) || to.Count == MaxEntries) continue;
            // Ridge shows no single cores.
            if (device == 0 && (s.Name.Contains("#") || s.Name.Contains("Distance"))) continue;
            to.Add(new Entry { Device = device, Kind = kind, Value = v, Label = s.Name });
        }
        foreach (var sub in hw.SubHardware) Collect(sub, device, to);
    }

    static int sequence;

    static void Publish(MemoryMappedViewAccessor view, int state, List<Entry> entries)
    {
        view.Write(8, ++sequence);
        Thread.MemoryBarrier();
        view.Write(12, entries.Count);
        view.Write(16, GetTickCount64());
        view.Write(24, state);
        for (int i = 0; i < entries.Count; i++)
        {
            int at = HeaderSize + i * EntrySize;
            view.Write(at, entries[i].Device);
            view.Write(at + 4, entries[i].Kind);
            view.Write(at + 8, entries[i].Value);
            var label = new byte[LabelBytes];
            string name = entries[i].Label.Length > LabelBytes / 2 - 1 ? entries[i].Label.Substring(0, LabelBytes / 2 - 1) : entries[i].Label;
            Encoding.Unicode.GetBytes(name, 0, name.Length, label, 0);
            view.WriteArray(at + 16, label, 0, LabelBytes);
        }
        Thread.MemoryBarrier();
        view.Write(8, ++sequence);
    }

    [System.Runtime.InteropServices.DllImport("kernel32.dll")]
    static extern ulong GetTickCount64();
}
