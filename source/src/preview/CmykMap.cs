using System;
using System.Diagnostics;
using System.IO;
using System.Text;
using System.Threading;

// One page of process inks, independent of screen zoom and the RGB display conversion.
sealed class CmykMap
{
    const int Edge = 3000;
    const string Digest = "1FF045EEAB80A108A39760578001A547A31E8B663905F064088C4B2F82CBCF7F";
    readonly int width, height;
    readonly byte[] pixels;
    internal RgbMask Rgb;

    static string Line(Stream stream)
    {
        var line = new StringBuilder();
        while (line.Length < 64) {
            int b = stream.ReadByte();
            if (b == -1) throw new EndOfStreamException();
            if (b == '\n') return line.ToString().TrimEnd('\r');
            line.Append((char)b);
        }
        throw new InvalidDataException();
    }

    static int Dimension(string line, string prefix)
    {
        int value;
        if (!line.StartsWith(prefix,StringComparison.Ordinal) ||
            !int.TryParse(line.Substring(prefix.Length),out value) || value < 1 || value > Edge + 1)
            throw new InvalidDataException();
        return value;
    }

    internal CmykMap(Stream stream)
    {
        if (Line(stream) != "P7") throw new InvalidDataException();
        width = Dimension(Line(stream),"WIDTH ");
        height = Dimension(Line(stream),"HEIGHT ");
        if (Line(stream) != "DEPTH 4" || Line(stream) != "MAXVAL 255" ||
            Line(stream) != "TUPLTYPE CMYK" || Line(stream) != "ENDHDR")
            throw new InvalidDataException();
        pixels = new byte[width * height * 4];
        int offset = 0;
        while (offset < pixels.Length) {
            int n = stream.Read(pixels,offset,pixels.Length-offset);
            if (n == 0) throw new EndOfStreamException();
            offset += n;
        }
    }

    internal void Sample(double x, double y, int[] ink)
    {
        int offset = ((int)(y*height)*width + (int)(x*width))*4;
        for (int i=0; i<4; i++) ink[i] = (pixels[offset+i]*100+127)/255;
    }

    internal static CmykMap Read(string file, int page, string layers, CancellationToken token)
    {
        var program = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData),
            "TrimBox","MuPDF","1.28.5","mutool.exe");
        CraftEngine.CheckProgram(program,Digest);
        var args = new StringBuilder("draw -q -F pam -c cmyk -M 1 -A 0 -w ");
        args.Append(Edge).Append(" -h ").Append(Edge);
        // mutool numbers individual OCGs from 1, in PDF /OCGs array order.
        if (layers != null) {
            for (int i=0; i<layers.Length; i++)
                args.Append(layers[i]=='1' ? " -Z " : " -z ").Append(i+1);
        }
        args.Append(" -o - \"").Append(file).Append("\" ").Append(page+1);
        var start = new ProcessStartInfo(program,args.ToString()) {
            WorkingDirectory = Path.GetDirectoryName(program), UseShellExecute = false,
            CreateNoWindow = true, RedirectStandardOutput = true, RedirectStandardError = true
        };
        token.ThrowIfCancellationRequested();
        using (var limit = CancellationTokenSource.CreateLinkedTokenSource(token))
        using (var process = Process.Start(start)) {
            Action stop = delegate { try { process.Kill(); } catch (Exception) {} };
            using (limit.Token.Register(stop)) {
                limit.CancelAfter(30000);
                try {
                    process.BeginErrorReadLine();
                    var map = new CmykMap(process.StandardOutput.BaseStream);
                    process.WaitForExit();
                    if (process.ExitCode != 0 || limit.IsCancellationRequested) throw new InvalidDataException();
                    try { map.Rgb = RgbMask.Read(program,file,page,layers,limit.Token); }
                    catch (Exception) { /* CMYK render remains usable. */ }
                    return map;
                } finally { if (!process.HasExited) stop(); }
            }
        }
    }
}
