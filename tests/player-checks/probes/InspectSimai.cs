// Offline probe for the public Simai fixtures. Compile separately against the specified MajSimai build.
#nullable enable

using System;
using System.Collections.Generic;
using System.Globalization;
using System.IO;
using System.Linq;
using System.Text.Json;
using MajSimai;

CultureInfo.DefaultThreadCurrentCulture = CultureInfo.InvariantCulture;
if (args.Length != 1)
{
    Console.Error.WriteLine("Expected one maidata.txt path.");
    return 2;
}

var runs = new List<object>();
foreach (var mode in new[] { SimaiParserOptions.Strict, SimaiParserOptions.Lenient })
{
    using var input = File.OpenRead(args[0]);
    var file = SimaiParser.Parse(input, mode);
    var charts = new List<object>();
    for (int i = 0; i < file.Charts.Length; i++)
    {
        var chart = file.Charts[i];
        if (chart.IsEmpty) continue;
        var points = new List<object>();
        foreach (var point in chart.NoteTimings)
        {
            var notes = point.Notes.Select(note => new
            {
                kind = note.Type.ToString(),
                key = note.StartPosition,
                area = note.TouchArea,
                hold = note.HoldTime,
                slideStart = note.SlideStartTime,
                slideDuration = note.SlideTime,
                isBreak = note.IsBreak,
                isEx = note.IsEx
            });
            points.Add(new { time = point.Timing, bpm = point.Bpm, speed = point.HSpeed, notes });
        }
        charts.Add(new { index = i + 1, level = chart.Level, points });
    }
    runs.Add(new { strict = mode.IsStrict, offset = file.Offset, charts });
}
Console.WriteLine(JsonSerializer.Serialize(runs));
return 0;
