using System;
using System.Collections.Generic;
using System.Globalization;
using System.IO;
using System.Linq;
using System.Threading;
using System.Threading.Tasks;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Media;

// Отчёт относится к исходному PDF, включая слои, скрытые только в просмотрщике.
static class PdfChecks
{
    internal sealed class Entry {
        public int Level;
        public string Label, Value;
    }
    internal sealed class Sheet {
        public int Level;
        public string SizeSource, WidthMm, HeightMm;
        public readonly Dictionary<string,Rect> Boxes = new Dictionary<string,Rect>();
        public readonly List<Entry> Values = new List<Entry>();
        public readonly List<Entry> Issues = new List<Entry>();
    }
    internal sealed class Report {
        public int Level;
        public string Error;
        public readonly List<Sheet> Pages = new List<Sheet>();
    }

    internal static Report Read(string file, int limit, CancellationToken token)
    {
        return QuickCheck.Run(file,limit,token,delegate(StreamReader input) {
            var result = new Report { Level = int.Parse(input.ReadLine()) };
            if (result.Level < 1 || result.Level > 3) throw new InvalidDataException();
            Sheet sheet = null;
            string line;
            while ((line = input.ReadLine()) != null) {
                var parts = line.Split('\t');
                if (parts.Length < 2) throw new InvalidDataException();
                switch (parts[0]) {
                    case "Error":
                        result.Error = parts[1];
                        return result;
                    case "Page":
                        if (parts.Length != 5) throw new InvalidDataException();
                        sheet = new Sheet { Level = int.Parse(parts[1]), SizeSource = parts[2],
                            WidthMm = parts[3], HeightMm = parts[4] };
                        if (sheet.Level < 1 || sheet.Level > 3) throw new InvalidDataException();
                        result.Pages.Add(sheet);
                        break;
                    case "Box":
                        if (sheet == null || parts.Length != 6) throw new InvalidDataException();
                        var p = parts.Skip(2).Select(v => double.Parse(v,CultureInfo.InvariantCulture)).ToArray();
                        sheet.Boxes.Add(parts[1],new Rect(new Point(p[0],p[1]),new Point(p[2],p[3])));
                        break;
                    case "End":
                        if (sheet == null || result.Pages.Count != int.Parse(parts[1]))
                            throw new InvalidDataException();
                        return result;
                    default:
                        int level = int.Parse(parts[0]);
                        if (sheet == null || level < 0 || level > 3) throw new InvalidDataException();
                        if (parts.Length == 2) sheet.Issues.Add(new Entry { Level = level, Value = parts[1] });
                        else sheet.Values.Add(new Entry { Level = level, Label = parts[1], Value = parts[2] });
                        break;
                }
            }
            throw new InvalidDataException();
        });
    }

}
