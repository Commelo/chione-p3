// Processo auxiliar que lê os sensores do PC pelo LibreHardwareMonitor.
//
// O app principal conversa com ele por texto, uma linha por mensagem:
//   ao abrir   -> {"admin":bool,"partial":bool,"sensors":[{"id","hardware","type","name"}]}
//   watch a b  -> passa a ler só os sensores a e b (sem resposta)
//   update     -> [{"id","value"}] dos sensores observados
//   quit       -> encerra
// Se a entrada fechar, ele encerra sozinho: assim nunca sobra rodando depois
// que o app principal termina.
//
// Com `--dump <arquivo>` ele grava a lista completa, com valores, e sai.
//
// Com `--only cpu,gpu` ele abre só essas categorias (cpu, gpu, motherboard,
// memory, storage, psu, battery, powermonitor, controller) e avisa
// `"partial":true`. Sondar o hardware inteiro logo
// depois do boot coincidiu com um travamento do driver de vídeo; a abertura
// completa fica para quando o usuário pede a busca.

using System;
using System.Collections.Generic;
using System.Globalization;
using System.IO;
using System.Runtime;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading;
using LibreHardwareMonitor.Hardware;

namespace SensorWorker;

/// Um sensor e o hardware que precisa ser atualizado para ele ter valor novo:
/// o dono e os pais dele, do mais externo para o mais interno.
sealed record Entry(ISensor Sensor, IHardware Owner, IHardware[] Chain);

static class Program
{
    [DllImport("shell32.dll")]
    static extern bool IsUserAnAdmin();

    static int Main(string[] args)
    {
        Console.OutputEncoding = new UTF8Encoding(false);

        HashSet<Category>? only = ParseOnly(args);
        bool all = only is null;

        var computer = new Computer
        {
            IsCpuEnabled = all || only!.Contains(Category.Cpu),
            IsGpuEnabled = all || only!.Contains(Category.Gpu),
            IsMotherboardEnabled = all || only!.Contains(Category.Motherboard),
            IsMemoryEnabled = all || only!.Contains(Category.Memory),
            IsStorageEnabled = all || only!.Contains(Category.Storage),
            IsPsuEnabled = all || only!.Contains(Category.Psu),
            IsBatteryEnabled = all || only!.Contains(Category.Battery),
            IsPowerMonitorEnabled = all || only!.Contains(Category.PowerMonitor),
            IsControllerEnabled = all || only!.Contains(Category.Controller),
            // Rede não interessa ao display e é a parte que mais varia.
            IsNetworkEnabled = false,
        };
        computer.Open();

        var entries = new List<Entry>();
        foreach (var hardware in computer.Hardware)
            Collect(hardware, new List<IHardware>(), entries);

        try
        {
            if (args.Length == 2 && args[0] == "--dump")
            {
                Dump(entries, args[1]);
                return 0;
            }
            Serve(computer, entries, !all);
            return 0;
        }
        finally
        {
            computer.Close();
        }
    }

    /// Percorre o hardware e os sub-hardwares, guardando cada sensor.
    static void Collect(IHardware hardware, List<IHardware> parents, List<Entry> entries)
    {
        var chain = new List<IHardware>(parents) { hardware };
        foreach (var sensor in hardware.Sensors)
            entries.Add(new Entry(sensor, hardware, chain.ToArray()));
        foreach (var sub in hardware.SubHardware)
            Collect(sub, chain, entries);
    }

    /// As categorias que podem ser fechadas quando nenhum sensor delas está
    /// em uso. Um tipo de hardware fora delas fica sempre aberto.
    enum Category { Cpu, Gpu, Motherboard, Memory, Storage, Psu, Battery, PowerMonitor, Controller }

    static Category? CategoryOf(HardwareType type) => type switch
    {
        HardwareType.Cpu => Category.Cpu,
        HardwareType.GpuNvidia or HardwareType.GpuAmd or HardwareType.GpuIntel => Category.Gpu,
        HardwareType.Motherboard or HardwareType.SuperIO or HardwareType.EmbeddedController
            => Category.Motherboard,
        HardwareType.Memory => Category.Memory,
        HardwareType.Storage => Category.Storage,
        HardwareType.Psu => Category.Psu,
        HardwareType.Battery => Category.Battery,
        HardwareType.PowerMonitor => Category.PowerMonitor,
        HardwareType.Cooler => Category.Controller,
        _ => null,
    };

    /// Lê `--only cpu,gpu`. Sem o argumento, ou com uma categoria que este
    /// programa não conhece, devolve `null`: abre tudo.
    static HashSet<Category>? ParseOnly(string[] args)
    {
        if (args.Length != 2 || args[0] != "--only") return null;
        var only = new HashSet<Category>();
        foreach (var name in args[1].Split(',', StringSplitOptions.RemoveEmptyEntries))
        {
            if (!Enum.TryParse<Category>(name, ignoreCase: true, out var category)
                || !Enum.IsDefined(category))
                return null;
            only.Add(category);
        }
        return only;
    }

    static bool IsOpen(Computer computer, Category category) => category switch
    {
        Category.Cpu => computer.IsCpuEnabled,
        Category.Gpu => computer.IsGpuEnabled,
        Category.Motherboard => computer.IsMotherboardEnabled,
        Category.Memory => computer.IsMemoryEnabled,
        Category.Storage => computer.IsStorageEnabled,
        Category.Psu => computer.IsPsuEnabled,
        Category.Battery => computer.IsBatteryEnabled,
        Category.PowerMonitor => computer.IsPowerMonitorEnabled,
        _ => computer.IsControllerEnabled,
    };

    static void SetOpen(Computer computer, Category category, bool open)
    {
        switch (category)
        {
            case Category.Cpu: computer.IsCpuEnabled = open; break;
            case Category.Gpu: computer.IsGpuEnabled = open; break;
            case Category.Motherboard: computer.IsMotherboardEnabled = open; break;
            case Category.Memory: computer.IsMemoryEnabled = open; break;
            case Category.Storage: computer.IsStorageEnabled = open; break;
            case Category.Psu: computer.IsPsuEnabled = open; break;
            case Category.Battery: computer.IsBatteryEnabled = open; break;
            case Category.PowerMonitor: computer.IsPowerMonitorEnabled = open; break;
            default: computer.IsControllerEnabled = open; break;
        }
    }

    /// Devolve ao sistema a memória que sobrou de abrir ou fechar hardware.
    static void Compact()
    {
        GCSettings.LargeObjectHeapCompactionMode = GCLargeObjectHeapCompactionMode.CompactOnce;
        GC.Collect(GC.MaxGeneration, GCCollectionMode.Aggressive, true, true);
    }

    /// De quantas em quantas leituras o lixo é recolhido.
    const int CollectEvery = 30;

    static void Serve(Computer computer, List<Entry> entries, bool partial)
    {
        var byId = new Dictionary<string, Entry>();
        // De que categoria é cada sensor; vale mesmo com a categoria fechada.
        var categoryOf = new Dictionary<string, Category?>();
        foreach (var entry in entries)
        {
            string id = entry.Sensor.Identifier.ToString();
            byId[id] = entry;
            categoryOf[id] = CategoryOf(entry.Chain[0].HardwareType);
        }

        var catalog = new StringBuilder();
        catalog.Append("{\"admin\":").Append(IsUserAnAdmin() ? "true" : "false");
        catalog.Append(",\"partial\":").Append(partial ? "true" : "false");
        catalog.Append(",\"sensors\":[");
        for (int i = 0; i < entries.Count; i++)
        {
            if (i > 0) catalog.Append(',');
            WriteDescription(catalog, entries[i]);
            catalog.Append('}');
        }
        catalog.Append("]}");
        Send(catalog.ToString());

        // Abrir o hardware e montar a lista deixa muito lixo na memória;
        // daqui em diante o processo só faz leituras pequenas.
        Compact();

        var watched = new List<Entry>();
        // Cada hardware é atualizado uma vez só, mesmo com vários sensores.
        var toUpdate = new List<IHardware>();
        int updates = 0;

        while (Console.In.ReadLine() is { } line)
        {
            line = line.Trim();
            if (line == "quit") break;

            if (line == "update")
            {
                foreach (var hardware in toUpdate)
                {
                    try { hardware.Update(); } catch { /* leitura falha vira valor nulo */ }
                }
                var reply = new StringBuilder("[");
                for (int i = 0; i < watched.Count; i++)
                {
                    if (i > 0) reply.Append(',');
                    reply.Append("{\"id\":");
                    WriteString(reply, watched[i].Sensor.Identifier.ToString());
                    reply.Append(",\"value\":");
                    WriteValue(reply, watched[i].Sensor.Value);
                    reply.Append('}');
                }
                reply.Append(']');
                Send(reply.ToString());

                // Cada leitura deixa um pouco de lixo, e o .NET só limparia
                // depois de juntar dezenas de MB. Limpar de tempos em tempos
                // mantém a memória do processo estável.
                if (++updates % CollectEvery == 0) GC.Collect();
            }
            else if (line == "watch" || line.StartsWith("watch "))
            {
                watched.Clear();
                toUpdate.Clear();
                var ids = line.Split(' ', StringSplitOptions.RemoveEmptyEntries)[1..];

                // Fecha as categorias sem sensor em uso e abre as que voltaram
                // a ser pedidas: discos, memória e placa-mãe ocupam dezenas
                // de MB mesmo parados.
                var needed = new HashSet<Category>();
                foreach (var id in ids)
                {
                    if (categoryOf.TryGetValue(id, out var category) && category is { } known)
                        needed.Add(known);
                }
                bool changed = false;
                foreach (var category in Enum.GetValues<Category>())
                {
                    bool open = needed.Contains(category);
                    if (IsOpen(computer, category) == open) continue;
                    SetOpen(computer, category, open);
                    changed = true;
                }
                if (changed)
                {
                    // Os sensores são objetos novos depois de reabrir.
                    entries.Clear();
                    byId.Clear();
                    foreach (var hardware in computer.Hardware)
                        Collect(hardware, new List<IHardware>(), entries);
                    foreach (var entry in entries)
                        byId[entry.Sensor.Identifier.ToString()] = entry;
                    Compact();
                }

                foreach (var id in ids)
                {
                    if (!byId.TryGetValue(id, out var entry) || watched.Contains(entry)) continue;
                    watched.Add(entry);
                    foreach (var hardware in entry.Chain)
                    {
                        if (!toUpdate.Contains(hardware)) toUpdate.Add(hardware);
                    }
                }
            }
        }
    }

    static void Dump(List<Entry> entries, string path)
    {
        // Vários sensores (uso, potência) só têm valor a partir da segunda
        // leitura, porque medem a diferença entre duas.
        for (int round = 0; round < 2; round++)
        {
            if (round > 0) Thread.Sleep(1000);
            var done = new HashSet<IHardware>();
            foreach (var entry in entries)
            {
                foreach (var hardware in entry.Chain)
                {
                    if (!done.Add(hardware)) continue;
                    try { hardware.Update(); } catch { }
                }
            }
        }

        var text = new StringBuilder();
        text.Append("{\"admin\":").Append(IsUserAnAdmin() ? "true" : "false");
        text.Append(",\"sensors\":[\n");
        for (int i = 0; i < entries.Count; i++)
        {
            if (i > 0) text.Append(",\n");
            WriteDescription(text, entries[i]);
            text.Append(",\"value\":");
            WriteValue(text, entries[i].Sensor.Value);
            text.Append('}');
        }
        text.Append("\n]}\n");
        File.WriteAllText(path, text.ToString(), new UTF8Encoding(false));
    }

    /// Escreve os campos que descrevem um sensor, deixando o objeto aberto.
    static void WriteDescription(StringBuilder text, Entry entry)
    {
        text.Append("{\"id\":");
        WriteString(text, entry.Sensor.Identifier.ToString());
        text.Append(",\"hardware\":");
        // Alguns discos devolvem o nome com caracteres nulos no fim.
        WriteString(text, (entry.Owner.Name ?? "").Trim('\0', ' '));
        text.Append(",\"hardware_type\":");
        WriteString(text, entry.Chain[0].HardwareType.ToString().ToLowerInvariant());
        text.Append(",\"type\":");
        WriteString(text, entry.Sensor.SensorType.ToString().ToLowerInvariant());
        text.Append(",\"name\":");
        WriteString(text, entry.Sensor.Name ?? "");
    }

    static void Send(string line)
    {
        Console.Out.Write(line);
        Console.Out.Write('\n');
        Console.Out.Flush();
    }

    static void WriteValue(StringBuilder text, float? value)
    {
        if (value is { } number && float.IsFinite(number))
            text.Append(number.ToString("0.###", CultureInfo.InvariantCulture));
        else
            text.Append("null");
    }

    static void WriteString(StringBuilder text, string value)
    {
        text.Append('"');
        foreach (char c in value)
        {
            switch (c)
            {
                case '"': text.Append("\\\""); break;
                case '\\': text.Append("\\\\"); break;
                case '\n': text.Append("\\n"); break;
                case '\r': text.Append("\\r"); break;
                case '\t': text.Append("\\t"); break;
                default:
                    if (c < 32) text.Append("\\u").Append(((int)c).ToString("x4"));
                    else text.Append(c);
                    break;
            }
        }
        text.Append('"');
    }
}
