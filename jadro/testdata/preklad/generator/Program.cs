// Generátor zlatých súborov pre jadro/src/preklad – výstupy IRIS 0.6.2, s ktorými sa porovnáva prepis do Rustu.
// Len ručne (v CI sa nestavia); pozri ../README.md.
//   zlate <jadro/testdata/preklad>               malé modely .iris a zlaté súbory (*.json); vstup: tokenizer/*.model
//   znaky <jadro/src/preklad/znaky.rs>           tabuľky písmen a číslic UTF-16 podľa .NET (char.IsLetter, IsDigit)
//   skutocne <priečinok s .iris> <výstup.json>   tokenizácia skutočnými modelmi (ručná skúška, modely nie sú v repozitári)
//   jadra <jadro/testdata/preklad> <výstup.json> výstupy výpočtových jadier pre pevné vstupy a preklady malých modelov
//                                                 v aritmetike tohto behu: A (AVX2 + FMA) alebo B (DOTNET_EnableAVX2=0)
using System.Globalization;
using System.Numerics;
using System.Runtime.Intrinsics;
using System.Runtime.Intrinsics.X86;
using System.Security.Cryptography;
using System.Text;
using System.Text.Encodings.Web;
using System.Text.Json;
using System.Text.Json.Nodes;
using Iris.Model;
using Iris.Numerics;
using Iris.Tokenization;
using Iris.Translation;

return args switch
{
    ["zlate", var dir] => Zlate(dir),
    ["znaky", var file] => Znaky(file),
    ["skutocne", var dir, var file] => Skutocne(dir, file),
    ["jadra", var dir, var file] => Jadra(dir, file),
    _ => Pouzitie(),
};

static int Pouzitie()
{
    Console.Error.WriteLine("použitie: generator zlate <priečinok> | znaky <znaky.rs> | skutocne <priečinok s modelmi> <výstup.json> | jadra <priečinok> <výstup.json>");
    return 2;
}

static int Zlate(string dir)
{
    var tok = Path.Combine(dir, "tokenizer");
    var user = File.ReadAllBytes(Path.Combine(tok, "user.model"));
    var bytes = File.ReadAllBytes(Path.Combine(tok, "bytes.model"));
    var nfkc = File.ReadAllBytes(Path.Combine(tok, "nfkc.model"));

    // A: int8, relu, značka cieľa >>slk<< (+ >>pol<< len v slovníku ako v ru-cs), renormalize, zdroj user, cieľ bytes
    var a = Slovnik([user], [bytes], [">>ces<<", ">>slk<<", ">>pol<<"], 0, 1);
    var pad = a.Count;
    a["<pad>"] = pad;
    var configA = Konfig(44, 2, 1, 4, 4, 76, 76, a.Count, 48, "relu", pad, 0, 1,
        new() { ["</s>"] = 0, ["<unk>"] = 1, ["<pad>"] = pad, [">>ces<<"] = a[">>ces<<"]!.GetValue<int>(), [">>slk<<"] = a[">>slk<<"]!.GetValue<int>() });
    configA["target_token"] = ">>slk<<";
    configA["pair"] = "cs-sk";
    configA["generation"] = new JsonObject { ["num_beams"] = 4, ["max_length"] = 12, ["length_penalty"] = 1.0, ["early_stopping"] = false,
        ["bad_tokens"] = new JsonArray(pad), ["forced_eos"] = new JsonArray(0), ["renormalize"] = true };
    var temp = Path.Combine(Path.GetTempPath(), $"kometa-mala-{Guid.NewGuid():N}.iris");
    MalyModel(temp, configA, a, user, bytes, 42);
    using (var f32 = ModelFile.Load(temp))
    {
        Quantizer.Write(f32, Path.Combine(dir, "mala-int8.iris"));
    }

    File.Delete(temp);

    // B: float32, swish, bez značky, zdroj aj cieľ user; </s>, <unk> uprostred slovníka; iné hlavy a ffn dekodéra
    var b = Slovnik([user], [], [], 5, 9);
    var padB = b.Count;
    b["<pad>"] = padB;
    var configB = Konfig(44, 1, 1, 4, 2, 76, 60, b.Count, 40, "swish", padB, 5, 9, new() { ["</s>"] = 5, ["<unk>"] = 9, ["<pad>"] = padB });
    configB["scale_embedding"] = false;
    configB["layer_norm_eps"] = 1e-6;
    configB["generation"] = new JsonObject { ["num_beams"] = 3, ["max_length"] = 10, ["length_penalty"] = 0.8, ["early_stopping"] = "never",
        ["bad_tokens"] = new JsonArray(padB), ["forced_eos"] = new JsonArray(5) };
    MalyModel(Path.Combine(dir, "mala-f32.iris"), configB, b, user, user, 43);

    var modely = new JsonArray();
    var marian = new JsonArray();
    var preklady = new JsonArray();
    var texty = TextyMarian(Path.Combine(tok, "expected.json"));
    foreach (var name in new[] { "mala-int8.iris", "mala-f32.iris" })
    {
        var path = Path.Combine(dir, name);
        using var file = ModelFile.Load(path);
        modely.Add(OpisModelu(name, path, file));
        var translator = Translator.Load(file);
        marian.Add(Tokenizer(name, new JsonObject { ["iris"] = name }, translator.Tokenizer, texty, translator.Model.Config.VocabSize));
        preklady.Add(Preklady(name, translator));
    }

    // tokenizér s pravidlami NFKC (nfkc.model ako zdroj aj cieľ), so značkou cieľa aj bez nej
    var nModel = SentencePieceModel.Parse(nfkc);
    var nVocab = Slovnik([nfkc], [], [">>slk<<", ">>ces<<"], 0, 1);
    var nPad = nVocab.Count;
    nVocab["<pad>"] = nPad;
    var vocab = nVocab.ToDictionary(p => p.Key, p => p.Value!.GetValue<int>());
    var specials = new Dictionary<string, int> { ["</s>"] = 0, ["<unk>"] = 1, ["<pad>"] = nPad, [">>slk<<"] = vocab[">>slk<<"] };
    foreach (var label in new string?[] { null, ">>slk<<" })
    {
        var zdroj = new JsonObject
        {
            ["spm"] = "tokenizer/nfkc.model", ["slovnik"] = new JsonArray([.. vocab.Select(p => (JsonNode)new JsonArray(p.Key, p.Value))]),
            ["specialne"] = new JsonObject([.. specials.Select(p => KeyValuePair.Create(p.Key, (JsonNode?)p.Value))]),
            ["unk"] = 1, ["eos"] = 0, ["znacka"] = label,
        };
        marian.Add(Tokenizer(label is null ? "nfkc" : "nfkc-znacka", zdroj, new MarianTokenizer(nModel, nModel, vocab, specials, 1, 0, label), texty, nPad + 1));
    }

    Zapis(Path.Combine(dir, "modely.json"), modely);
    Zapis(Path.Combine(dir, "marian.json"), marian);
    Zapis(Path.Combine(dir, "preklady.json"), preklady);
    Zapis(Path.Combine(dir, "konfig.json"), Konfiguracie());
    Zapis(Path.Combine(dir, "vety.json"), new JsonArray([.. TextyViet().Select(t => (JsonNode)new JsonObject
    {
        ["text"] = t,
        ["useky"] = new JsonArray([.. Segmenter.Split(t).Select(s => (JsonNode)new JsonArray(s.Text, s.IsSentence))]),
    })]));
    Zapis(Path.Combine(dir, "znaky.json"), VzorkaZnakov());
    return 0;
}

// slovník: </s> a <unk> na daných miestach, kúsky zdrojových modelov (normálne a používateľské), normálne kúsky cieľových
// a bajty pod 0x80, potom značky; <pad> pridá volajúci na koniec
static JsonObject Slovnik(byte[][] sources, byte[][] targets, string[] labels, int eos, int unk)
{
    var pieces = new List<string>();
    void Add(string p)
    {
        if (!pieces.Contains(p) && p is not ("</s>" or "<unk>" or "<pad>"))
        {
            pieces.Add(p);
        }
    }

    foreach (var p in sources.SelectMany(s => SentencePieceModel.Parse(s).Pieces).Where(p => p.Type is PieceType.Normal or PieceType.UserDefined))
    {
        Add(p.Text);
    }

    foreach (var p in targets.SelectMany(s => SentencePieceModel.Parse(s).Pieces))
    {
        if (p.Type == PieceType.Normal || (p.Type == PieceType.Byte && Convert.ToByte(p.Text[3..5], 16) < 0x80))
        {
            Add(p.Text);
        }
    }

    pieces.AddRange(labels);
    pieces.Insert(Math.Min(eos, unk), eos < unk ? "</s>" : "<unk>");
    pieces.Insert(Math.Max(eos, unk), eos < unk ? "<unk>" : "</s>");
    var vocabulary = new JsonObject();
    foreach (var p in pieces)
    {
        vocabulary[p] = vocabulary.Count;
    }

    return vocabulary;
}

static JsonObject Konfig(int d, int enc, int dec, int encHeads, int decHeads, int encFfn, int decFfn, int v, int positions, string activation,
    int pad, int eos, int unk, Dictionary<string, int> specials) => new()
{
    ["d_model"] = d, ["encoder_layers"] = enc, ["decoder_layers"] = dec, ["encoder_heads"] = encHeads, ["decoder_heads"] = decHeads,
    ["encoder_ffn"] = encFfn, ["decoder_ffn"] = decFfn, ["vocab_size"] = v, ["max_positions"] = positions, ["activation"] = activation,
    ["scale_embedding"] = true, ["layer_norm_eps"] = 1e-5, ["pad_id"] = pad, ["eos_id"] = eos, ["unk_id"] = unk, ["decoder_start_id"] = pad,
    ["special_tokens"] = new JsonObject([.. specials.Select(p => KeyValuePair.Create(p.Key, (JsonNode?)p.Value))]),
};

// náhodné váhy ako TinyModel v skúškach IRIS (rovnaké mená tenzorov ako skutočné modely)
static void MalyModel(string path, JsonObject config, JsonObject vocabulary, byte[] source, byte[] target, int seed)
{
    int d = config["d_model"]!.GetValue<int>(), v = config["vocab_size"]!.GetValue<int>();
    var random = new Random(seed);
    var tensors = new List<(string, int[], float[])>();
    void Add(string name, float scale, params int[] shape)
    {
        var values = new float[shape.Aggregate(1, (x, y) => x * y)];
        for (var i = 0; i < values.Length; i++)
        {
            values[i] = (float)((random.NextDouble() * 2 - 1) * scale);
        }

        tensors.Add((name, shape, values));
    }

    Add("embed", 0.5f, v, d);
    Add("out.bias", 1f, v);
    foreach (var (side, blocks, layers, ffn) in new[] { ("enc", new[] { "attn" }, "encoder_layers", "encoder_ffn"), ("dec", new[] { "self", "cross" }, "decoder_layers", "decoder_ffn") })
    {
        var width = config[ffn]!.GetValue<int>();
        for (var l = 0; l < config[layers]!.GetValue<int>(); l++)
        {
            foreach (var block in blocks)
            {
                foreach (var p in "qkvo")
                {
                    Add($"{side}.{l}.{block}.{p}.w", 0.3f, d, d);
                    Add($"{side}.{l}.{block}.{p}.b", 0.1f, d);
                }

                Add($"{side}.{l}.{block}.ln.g", 1f, d);
                Add($"{side}.{l}.{block}.ln.b", 0.1f, d);
            }

            Add($"{side}.{l}.ffn.1.w", 0.3f, width, d);
            Add($"{side}.{l}.ffn.1.b", 0.1f, width);
            Add($"{side}.{l}.ffn.2.w", 0.3f, d, width);
            Add($"{side}.{l}.ffn.2.b", 0.1f, d);
            Add($"{side}.{l}.ffn.ln.g", 1f, d);
            Add($"{side}.{l}.ffn.ln.b", 0.1f, d);
        }
    }

    ModelFile.Write(path, "marian", config, new JsonObject { ["source"] = "náhodný skúšobný model (generátor Komety)", ["license"] = "MIT" }, tensors,
        [("source.spm", source), ("target.spm", target), ("vocab.json", Encoding.UTF8.GetBytes(vocabulary.ToJsonString()))]);
}

static JsonObject OpisModelu(string name, string path, ModelFile file)
{
    var matrices = new JsonArray();
    foreach (var t in file.Tensors.Where(t => t.Name == "embed" || t.Name is "enc.0.attn.q.w" or "dec.0.ffn.2.w" or "enc.1.ffn.1.w"))
    {
        var m = file.Matrix(t.Name, t.Shape[0], t.Shape[1]);
        var first = new float[m.Columns];
        var last = new float[m.Columns];
        m.Row(0, first);
        m.Row(m.Rows - 1, last);
        matrices.Add((JsonNode)new JsonObject
        {
            ["nazov"] = t.Name, ["riadky"] = m.Rows, ["stlpce"] = m.Columns, ["int8"] = m.IsInt8,
            ["prvy"] = Bity(first), ["posledny"] = Bity(last),
        });
    }

    return new JsonObject
    {
        ["subor"] = name, ["sha256"] = Sha(File.ReadAllBytes(path)), ["velkost"] = new FileInfo(path).Length, ["druh"] = file.Kind,
        ["konfig"] = KonfigJson(MarianConfig.FromJson(file.Config)), ["povod"] = file.Provenance.DeepClone(),
        ["tenzory"] = new JsonArray([.. file.Tensors.Select(t => (JsonNode)new JsonObject
        {
            ["nazov"] = t.Name, ["typ"] = t.DType, ["tvar"] = new JsonArray([.. t.Shape.Select(s => (JsonNode)s)]), ["posun"] = t.Offset,
            ["dlzka"] = t.Length, ["sha256"] = Sha(file.Raw(t.Name).Bytes),
        })]),
        ["bloby"] = new JsonArray([.. file.BlobNames.Select(b => (JsonNode)new JsonObject
        {
            ["nazov"] = b, ["dlzka"] = file.Blob(b).Length, ["sha256"] = Sha(file.Blob(b)),
        })]),
        ["matice"] = matrices,
    };
}

static JsonObject KonfigJson(MarianConfig c) => new()
{
    ["d_model"] = c.DModel, ["encoder_layers"] = c.EncoderLayers, ["decoder_layers"] = c.DecoderLayers, ["encoder_heads"] = c.EncoderHeads,
    ["decoder_heads"] = c.DecoderHeads, ["encoder_ffn"] = c.EncoderFfn, ["decoder_ffn"] = c.DecoderFfn, ["vocab_size"] = c.VocabSize,
    ["max_positions"] = c.MaxPositions, ["activation"] = c.Activation, ["scale_embedding"] = c.ScaleEmbedding,
    ["layer_norm_eps"] = BitConverter.SingleToUInt32Bits(c.LayerNormEpsilon), ["pad_id"] = c.PadId, ["eos_id"] = c.EosId, ["unk_id"] = c.UnknownId,
    ["decoder_start_id"] = c.DecoderStartId,
    ["special_tokens"] = new JsonObject([.. c.SpecialTokens.OrderBy(p => p.Key, StringComparer.Ordinal).Select(p => KeyValuePair.Create(p.Key, (JsonNode?)p.Value))]),
    ["target_token"] = c.TargetToken, ["pair"] = c.Pair,
    ["num_beams"] = c.Generation.NumBeams, ["max_length"] = c.Generation.MaxLength,
    ["length_penalty"] = BitConverter.SingleToUInt32Bits(c.Generation.LengthPenalty), ["early_stopping"] = c.Generation.EarlyStopping.ToString().ToLowerInvariant(),
    ["bad_tokens"] = new JsonArray([.. c.Generation.BadTokens.Select(t => (JsonNode)t)]),
    ["forced_eos"] = new JsonArray([.. c.Generation.ForcedEosTokens.Select(t => (JsonNode)t)]), ["renormalize"] = c.Generation.Renormalize,
};

static JsonObject Tokenizer(string name, JsonObject source, MarianTokenizer tokenizer, List<string> texts, int vocabSize)
{
    var items = new JsonArray();
    var decoded = new JsonArray();
    foreach (var text in texts)
    {
        var ids = tokenizer.Encode(text);
        var target = tokenizer.EncodeTarget(text);
        items.Add((JsonNode)new JsonObject { ["text"] = text, ["ids"] = Cisla(ids), ["ciel"] = Cisla(target), ["spat"] = tokenizer.Decode(target) });
    }

    // dekódovanie aj zvláštnych postupností: špeciálne tokeny, id mimo slovníka, ▁ na rôznych miestach
    var random = new Random(7);
    for (var i = 0; i < 30; i++)
    {
        var ids = Enumerable.Range(0, random.Next(0, 12)).Select(_ => random.Next(0, vocabSize + 3)).ToArray();
        decoded.Add((JsonNode)new JsonObject { ["ids"] = Cisla(ids), ["text"] = tokenizer.Decode(ids) });
    }

    return new JsonObject { ["nazov"] = name, ["zdroj"] = source, ["texty"] = items, ["dekoduj"] = decoded };
}

static JsonObject Preklady(string name, Translator translator)
{
    var sentences = new JsonArray();
    foreach (var text in new[] { "The film premiere is tonight.", "IRIS <film> festival", ">> Доброе утро.", "", "night night night" })
    {
        var greedy = translator.RunModel(text, 1);
        var beam = translator.RunModel(text);
        sentences.Add((JsonNode)new JsonObject
        {
            ["text"] = text, ["zdroj"] = Cisla(greedy.SourceIds),
            ["greedy"] = new JsonObject { ["ids"] = Cisla(greedy.OutputIds), ["skore"] = BitConverter.SingleToUInt32Bits(greedy.Score), ["text"] = greedy.Text },
            ["luc"] = new JsonObject { ["ids"] = Cisla(beam.OutputIds), ["skore"] = BitConverter.SingleToUInt32Bits(beam.Score), ["text"] = beam.Text },
        });
    }

    var source = translator.Tokenizer.Encode("The film premiere is tonight.");
    var session = translator.Model.StartDecoding(translator.Model.Encode(source), 1);
    var logits = session.Step([translator.Model.Config.DecoderStartId]);
    // prvá veta je dlhšia než pozície modelu: IRIS ju rozdelí (pri čiarke alebo medzi slovami) a preloží po častiach
    var Long = "Film " + string.Join(" ", Enumerable.Repeat("film", 29)) + ", " + string.Join(" ", Enumerable.Repeat("premiere", 30)) +
               ". Night!\nIRIS festival.";
    var whole = translator.TranslateText(Long);
    return new JsonObject
    {
        ["subor"] = name, ["vety"] = sentences,
        ["prvy_krok"] = new JsonObject { ["zdroj"] = Cisla(source), ["logity"] = Bity(logits) },
        ["text"] = new JsonObject
        {
            ["vstup"] = Long, ["vystup"] = whole.Text,
            ["poznamky"] = new JsonArray([.. whole.Sentences.Select(s => (JsonNode?)s.Note)]),
        },
    };
}

static JsonArray Konfiguracie()
{
    JsonObject Base() => new()
    {
        ["d_model"] = 8, ["encoder_layers"] = 1, ["decoder_layers"] = 1, ["encoder_heads"] = 2, ["decoder_heads"] = 2, ["encoder_ffn"] = 16,
        ["decoder_ffn"] = 16, ["vocab_size"] = 10, ["max_positions"] = 20, ["pad_id"] = 9, ["eos_id"] = 0, ["unk_id"] = 1, ["decoder_start_id"] = 9,
    };
    var cases = new List<(string, Action<JsonObject>)>
    {
        ("predvolené hodnoty", _ => { }),
        ("všetko", c =>
        {
            c["activation"] = "relu"; c["scale_embedding"] = false; c["layer_norm_eps"] = 1e-6; c["pair"] = "ru-cs";
            c["special_tokens"] = new JsonObject { ["</s>"] = 0, ["<unk>"] = 1, ["<pad>"] = 9, [">>ces<<"] = 3 }; c["target_token"] = ">>ces<<";
            c["generation"] = new JsonObject { ["num_beams"] = 4, ["max_length"] = 21, ["length_penalty"] = 0.6, ["early_stopping"] = true,
                ["bad_tokens"] = new JsonArray(9), ["forced_eos"] = new JsonArray(0, 0), ["renormalize"] = true };
        }),
        ("early_stopping never", c => c["generation"] = new JsonObject { ["early_stopping"] = "never" }),
        ("early_stopping false", c => c["generation"] = new JsonObject { ["early_stopping"] = false }),
        ("early_stopping iný text", c => c["generation"] = new JsonObject { ["early_stopping"] = "sometimes" }),
        ("early_stopping číslo", c => c["generation"] = new JsonObject { ["early_stopping"] = 1 }),
        ("chýba d_model", c => c.Remove("d_model")),
        ("d_model nedeliteľný hlavami", c => c["d_model"] = 9),
        ("aktivácia gelu", c => c["activation"] = "gelu"),
        ("aktivácia silu", c => c["activation"] = "silu"),
        ("značka nie je špeciálny token", c => c["target_token"] = ">>pol<<"),
        ("značka bez >> <<", c => { c["special_tokens"] = new JsonObject { ["ces"] = 3 }; c["target_token"] = "ces"; }),
        ("max_length nad pozície", c => c["generation"] = new JsonObject { ["max_length"] = 22 }),
        ("max_length na hranici", c => c["generation"] = new JsonObject { ["max_length"] = 21 }),
        ("max_length 1", c => c["generation"] = new JsonObject { ["max_length"] = 1 }),
        ("zakázaný token mimo slovníka", c => c["generation"] = new JsonObject { ["bad_tokens"] = new JsonArray(10) }),
        ("zakázaný token null", c => c["generation"] = new JsonObject { ["bad_tokens"] = new JsonArray((JsonNode?)null) }),
        ("pad -1", c => c["pad_id"] = -1),
        ("pad 1.5", c => c["pad_id"] = 1.5),
        ("pad ako text", c => c["pad_id"] = "9"),
        ("pad mimo int", c => c["pad_id"] = 3000000000L),
        ("num_beams 0", c => c["generation"] = new JsonObject { ["num_beams"] = 0 }),
        ("num_beams null", c => c["generation"] = new JsonObject { ["num_beams"] = null }),
        ("aktivácia null", c => c["activation"] = null),
        ("d_model null", c => c["d_model"] = null),
        ("length_penalty celé číslo", c => c["generation"] = new JsonObject { ["length_penalty"] = 1 }),
        ("length_penalty nekonečno", c => c["generation"] = JsonNode.Parse("{\"length_penalty\": 1e39}")),
        ("layer_norm_eps text", c => c["layer_norm_eps"] = "1e-5"),
        ("scale_embedding text", c => c["scale_embedding"] = "true"),
        ("špeciálny token mimo slovníka", c => c["special_tokens"] = new JsonObject { ["x"] = 12 }),
        ("špeciálny token null", c => c["special_tokens"] = new JsonObject { ["x"] = null }),
        ("special_tokens pole", c => c["special_tokens"] = new JsonArray(1, 2)),
        ("generation číslo", c => c["generation"] = 5),
        ("bad_tokens text", c => c["generation"] = new JsonObject { ["bad_tokens"] = "x" }),
        ("vocab_size 0", c => c["vocab_size"] = 0),
        ("encoder_layers 0", c => c["encoder_layers"] = 0),
        ("eos na hranici slovníka", c => c["eos_id"] = 10),
        ("pair číslo", c => c["pair"] = 5),
        ("target_token null", c => c["target_token"] = null),
        ("renormalize text", c => c["generation"] = new JsonObject { ["renormalize"] = "yes" }),
    };
    var result = new JsonArray();
    foreach (var (description, change) in cases)
    {
        var config = Base();
        change(config);
        JsonNode? parsed;
        try
        {
            // prečítané z textu JSON ako v súbore modelu (hodnoty JsonElement sa prevádzajú inak než hodnoty vytvorené v kóde)
            parsed = KonfigJson(MarianConfig.FromJson((JsonObject)JsonNode.Parse(config.ToJsonString())!));
        }
        catch (Exception)
        {
            parsed = null;
        }

        result.Add((JsonNode)new JsonObject { ["popis"] = description, ["konfig"] = config, ["vysledok"] = parsed });
    }

    return result;
}

static List<string> TextyMarian(string expectedPath)
{
    var texts = new List<string>
    {
        "The film premiere is tonight.", "film premiere festival", "IRIS <film> premiere", "<film>IRIS", "the <film>", "IRISIRIS",
        ">> Доброе утро.", ">>Доброе утро.", ">> film night", "  >> film", ">> film << night", ">>", ">><<", ">><< film", ">>x<< film",
        ">>slk<< film", ">>ces<< film", ">>pol<< film", ">>pol<<film", ">>xx<< film", "  >>slk<< film", "  >>pol<< film", "film >>slk<< night",
        "film >>pol<< night", ">>slk<<", ">>slk<<>>ces<< film", "film</s>night <pad>", "</s>", "<unk>", "<pad>", "</s></s>", "<pad>>>pol<< film",
        "", " ", "   ", "\t", "\n", "a", "Premiéra filmu bude zajtra večer!", "Příběh: první řada, díl 1 (2026).", "Unknown 漢字 and Ελληνικά",
        "Emoji 🎬🍿", "Fullｗidth ＡＢＣ １２３ and ﬁ", "Tab\tand\nnew line", "Quotes “double” ‘single’ «guillemets» — dash … ellipsis",
        "▁film ▁", "e\u0301 ǎ ů", "\u00a0no\u00a0break\u3000space", "ÿ\u0080\u00ff", "festival award-winning studio release 2026 9/10",
    };
    using var expected = JsonDocument.Parse(File.ReadAllText(expectedPath));
    texts.AddRange(expected.RootElement.GetProperty("nfkc").EnumerateArray().Take(60).Select(e => e.GetProperty("text").GetString()!));
    return texts;
}

static string[] TextyViet() =>
[
    "Hello world. This is a test.", "Mr. Hale went to the city. He arrived at 5 p.m. It was late.", "Dr. Novák prišiel. Napr. Film bol dobrý.",
    "J. K. Malá napísala knihu. Potom odišla.", "Я живу на ул. Садовой, д. 5. Проф. Иванов пришёл.", "Т.е. это так. Г-н Петров ушёл.",
    "Это было 5 янв. 2020 г. Потом всё изменилось.", "Встреча в янв. Потом пошёл дождь.", "Музей им. Петрова. Дальше.", "Яблоки, груши и т.д. Затем пришёл он.",
    "Столы, стулья и т.п. Новое предложение.", "Это напр. Москва. Или Киев.", "См. 5 стр. Там всё.", "Стоит 100 руб. Дешево.", "Около 5 тыс. Людей.",
    ">> Доброе утро. >> Привет!", ">> Dobré ráno.\n>> Ahoj!", ">> Доброе утро.", "- Кто там? - Это я.", "What?! Really... Yes.",
    "He said \"Stop.\" Then he left.", "(Quoted.) Next one.", "«Привет». Как дела?", "«Привет.» Как дела?", "Line one\nLine two\r\nLine three\rLine four",
    "  leading and trailing  ", "\n\n", "", " ", "Wait… what? Yes… No.", "No. 5 is here. No. Five is there.", "Č. 7 je tu. Str. 12 tiež.",
    "Price is 3.14 dollars. Next.", "U.S. Army went. U.K. too.", "e.g. This one. i.e. That.", "Hi. 🎬 Movie starts.", "Hi. 𝐀 bold. 𝐚 small.",
    "Hi. ⅰ roman. Ⅱ roman. Ⓐ circled.", "Hi. ǅ titlecase. ʰ modifier.", "Hi. ٣ digit. ١٢ Arabic.", "Tabs\tbetween.\tSentences.",
    "NBSP\u00a0after. Next.", "Ideographic\u3000space. Next.", "Ends with abbreviation e.g.", "ıng. Test", "ING. Test", "ſt. Test", "İng. Test",
    "Ул. Садовая. Пр-т Мира. Д-р Петров.", "А. С. Петров родился. Это факт.", "Ё. Точка.", "Ok, thanks. , no.", "Ok. ; no. : yes.",
    "Šli sme. Ďalej.", "x. y. Z.", "abc.def. Next.", "a.b.c.d. Next.", "ab.cd. Next.", "т.к. Он ушёл.", "т.н. Метод.", "Он ушёл, т.к. Было поздно.",
    "Version 2.0. Released.", "End.\u2028Next.", "Hi!!! Hello??? OK?!", "Hi.\u201d Hello.", "Hi.) Hello.", "Hi.\"\" Hello.", "Mr.\nSmith.",
    "Prof. Novák a Doc. Malý. Ing. Kováč.", "pozn. Text. příp. Další.", "Sv. Juraj. Nám. Slobody.", "Wait.  Two spaces.", "Wait.\t\tTabs.",
    "Wait.\u3000\u3000X.", "1. 2. 3. Go.", "...", "!?", "\u2026Start.", "End.  ", "  End.\n", "Ул.\n", "Он сказал: \"Нет.\" И ушёл.",
];

static JsonObject VzorkaZnakov()
{
    // vzorka stabilných blokov (nie znaky pridané v Unicode 16/17); trieda: 1 medzera, 2 veľké, 4 písmeno, 8 číslica
    int[][] ranges = [[0x0000, 0x052F], [0x0590, 0x06FF], [0x0900, 0x097F], [0x1680, 0x1680], [0x1E00, 0x1FFF], [0x2000, 0x218B], [0x2460, 0x24FF],
        [0x3000, 0x303F], [0x4E00, 0x4E10], [0xA640, 0xA69F], [0xFB00, 0xFB4F], [0xFE70, 0xFEFF], [0xFF00, 0xFFEF], [0xD800, 0xD801], [0xDC00, 0xDC01]];
    var result = new JsonArray();
    foreach (var r in ranges)
    {
        var classes = new StringBuilder();
        for (var c = r[0]; c <= r[1]; c++)
        {
            var ch = (char)c;
            classes.Append("0123456789abcdef"[(char.IsWhiteSpace(ch) ? 1 : 0) | (char.IsUpper(ch) ? 2 : 0) | (char.IsLetter(ch) ? 4 : 0) | (char.IsDigit(ch) ? 8 : 0)]);
        }

        result.Add((JsonNode)new JsonObject { ["od"] = r[0], ["triedy"] = classes.ToString() });
    }

    var ignoreCase = new JsonArray();
    foreach (var (x, y) in new[] { ("ıng", "ing"), ("ſt", "st"), ("İng", "ing"), ("ING", "ing"), ("УЛ", "ул"), ("Ё", "ё"), ("ǅ", "ǆ"), ("K", "k"), ("Ꙁ", "ꙁ") })
    {
        ignoreCase.Add((JsonNode)new JsonArray(x, y, string.Equals(x, y, StringComparison.OrdinalIgnoreCase)));
    }

    return new JsonObject { ["triedy"] = result, ["ignore_case"] = ignoreCase };
}

static int Znaky(string file)
{
    List<(int, int)> Ranges(Func<char, bool> test)
    {
        var list = new List<(int, int)>();
        for (var c = 0; c <= 0xFFFF; c++)
        {
            if (!test((char)c))
            {
                continue;
            }

            if (list.Count > 0 && list[^1].Item2 == c - 1)
            {
                list[^1] = (list[^1].Item1, c);
            }
            else
            {
                list.Add((c, c));
            }
        }

        return list;
    }

    string Table(string name, string what, List<(int, int)> ranges)
    {
        var text = new StringBuilder($"/// {what}: rozsahy znakov UTF-16 (vrátane konca), zoradené.\n#[rustfmt::skip]\npub(super) const {name}: &[(u16, u16)] = &[\n");
        for (var i = 0; i < ranges.Count; i += 8)
        {
            text.Append("   ").AppendJoin("", ranges.Skip(i).Take(8).Select(r => $" (0x{r.Item1:X4}, 0x{r.Item2:X4}),")).Append('\n');
        }

        return text.Append("];\n").ToString();
    }

    File.WriteAllText(file,
        "//! Triedy znakov UTF-16 tak, ako ich vidí .NET 10 (`char.IsLetter`, `char.IsDigit`), aby delenie viet\n" +
        "//! sedelo s IRIS 0.6.2 aj pri zriedkavých znakoch. VYGENEROVANÉ generátorom\n" +
        $"//! `jadro/testdata/preklad/generator` (príkaz `znaky`, .NET {Environment.Version}) – ručne neupravovať.\n\n" +
        Table("PISMENA", "Písmená (kategórie Lu, Ll, Lt, Lm, Lo)", Ranges(char.IsLetter)) + "\n" +
        Table("CISLICE", "Desiatkové číslice (kategória Nd)", Ranges(char.IsDigit)));
    return 0;
}

static int Skutocne(string dir, string output)
{
    string[] texts =
    [
        "Доброе утро.", ">> Доброе утро.", ">>Доброе утро.", "- Привет! - Как дела?", "Я живу на ул. Садовой, д. 5.", "Проф. Иванов пришёл в 10 ч.",
        "Это было 5 янв. 2020 г.", "Т.е. ничего не случилось.", "Г-н Петров, вы здесь?", "Ёлки-палки, ёжик!", "Он сказал: «Нет».", "Цена — 1 000 руб.",
        "Что?! Правда…", "♪ Музыка играет ♪", "<i>Курсив</i>", "  Много   пробелов  ", "", "Ｔｅｓｔ ＡＢＣ １２３", "Эмодзи 🎬 тест", ">>ces<< Привет",
        ">>pol<< Привет", ">>slk<< Ahoj", "Dobré ráno.", ">> Dobré ráno.", "Příliš žluťoučký kůň úpěl ďábelské ódy.", "Např. tohle je věta.",
        "Ďakujem, ľúbim ťa.", "Good morning.", "It's 5 o'clock, isn't it?", "e\u0301 ﬁ ½ ™ ①", "</s> <unk> <pad>",
    ];
    var models = new JsonArray();
    foreach (var path in Directory.GetFiles(dir, "*.iris").OrderBy(p => p, StringComparer.Ordinal))
    {
        using var file = ModelFile.Load(path);
        var c = MarianConfig.FromJson(file.Config);
        var tokenizer = new MarianTokenizer(SentencePieceModel.Parse(file.Blob("source.spm")), SentencePieceModel.Parse(file.Blob("target.spm")),
            MarianTokenizer.ReadVocabulary(file.Blob("vocab.json")), c.SpecialTokens, c.UnknownId, c.EosId, c.TargetToken);
        var lines = string.Concat(file.Tensors.Select(t => $"{t.Name}|{t.DType}|{string.Join(",", t.Shape)}|{t.Offset}|{t.Length}\n"));
        var embed = file.Matrix("embed", c.VocabSize, c.DModel);
        var row = new float[c.DModel];
        embed.Row(c.EosId, row);
        using var stream = File.OpenRead(path);
        models.Add((JsonNode)new JsonObject
        {
            ["subor"] = Path.GetFileName(path), ["sha256"] = Convert.ToHexStringLower(SHA256.HashData(stream)), ["konfig"] = KonfigJson(c),
            ["tenzory"] = file.Tensors.Count, ["parametre"] = file.Tensors.Sum(t => t.Count), ["zoznam_sha256"] = Sha(Encoding.UTF8.GetBytes(lines)),
            ["slovnik"] = tokenizer.VocabularySize, ["embed_eos"] = Bity(row[..16]),
            ["texty"] = new JsonArray([.. texts.Select(t => (JsonNode)new JsonObject
            {
                ["text"] = t, ["ids"] = Cisla(tokenizer.Encode(t)), ["spat"] = tokenizer.Decode(tokenizer.EncodeTarget(t)),
            })]),
        });
    }

    Zapis(output, models);
    return 0;
}

// Výpočtové jadrá IRIS (Iris.Numerics) na pevných vstupoch z celočíselného generátora (Lcg – tie isté čísla v Ruste,
// bez libm) a preklady malých modelov – v aritmetike tohto behu. A: bežný beh na procesore s AVX2 + FMA; B: s premennou
// DOTNET_EnableAVX2=0 (ako IRIS -compat: 4 dráhy, bez FMA). Rust (jadro/src/preklad/skusky_jadra.rs) počíta to isté.
static int Jadra(string dir, string output)
{
    var a = RowKernelsSupported();
    var info = new JsonObject
    {
        ["aritmetika"] = a ? "A" : "B", ["cesta"] = VectorPath.Name, ["vector_float"] = Vector<float>.Count,
        ["avx2"] = Avx2.IsSupported, ["fma"] = Fma.IsSupported, ["v256"] = Vector256.IsHardwareAccelerated,
    };
    if (a != (Avx2.IsSupported && Fma.IsSupported) || Vector<float>.Count != (a ? 8 : 4))
    {
        Console.Error.WriteLine($"nečakaná aritmetika: {info.ToJsonString()}");
        return 1;
    }

    // husté vrstvy: float32 aj int8, s biasom aj bez, rôzne dĺžky riadku (zvyšok po ôsmich aj štyroch) a počty riadkov x
    var linear = new JsonArray();
    var seed = 100u;
    foreach (var int8 in new[] { false, true })
    {
        foreach (var (inputs, outputs) in new[] { (44, 13), (37, 9), (64, 6), (3, 5), (1024, 7) })
        {
            foreach (var n in new[] { 1, 2, 3, 4, 5, 9 })
            {
                foreach (var bias in new[] { true, false })
                {
                    seed++;
                    var m = Matica(int8, outputs, inputs, seed);
                    var x = Lcg(n * inputs, seed + 5000, 1.5f);
                    var b = bias ? Lcg(outputs, seed + 9000, 0.5f) : null;
                    var y = new float[n * outputs];
                    m.Linear(x, n, b, y);
                    linear.Add((JsonNode)new JsonObject
                    {
                        ["int8"] = int8, ["vstupy"] = inputs, ["vystupy"] = outputs, ["n"] = n, ["bias"] = bias, ["seed"] = seed, ["y"] = Bity(y),
                    });
                }
            }
        }
    }

    var dot = new JsonArray();
    foreach (var length in new[] { 0, 1, 3, 4, 7, 8, 9, 11, 16, 22, 44, 64, 100 })
    {
        var x = Lcg(length, (uint)(300 + length), 2f);
        var y = Lcg(length, (uint)(700 + length), 2f);
        dot.Add((JsonNode)new JsonObject { ["dlzka"] = length, ["vysledok"] = BitConverter.SingleToUInt32Bits(Kernels.Dot(x, y)) });
    }

    var layerNorm = new JsonArray();
    foreach (var (width, eps) in new[] { (44, 1e-5f), (1024, 1e-5f), (22, 1e-6f) })
    {
        var x = Lcg(2 * width, (uint)(1100 + width), 3f);
        Kernels.LayerNorm(x, 2, width, Lcg(width, 1200, 1f), Lcg(width, 1300, 0.1f), eps);
        layerNorm.Add((JsonNode)new JsonObject { ["sirka"] = width, ["eps"] = BitConverter.SingleToUInt32Bits(eps), ["y"] = Bity(x) });
    }

    var softmax = new JsonArray();
    var logSoftmax = new JsonArray();
    foreach (var length in new[] { 1, 5, 7, 8, 9, 37, 1000 })
    {
        var x = Lcg(length, (uint)(1500 + length), 6f);
        Kernels.Softmax(x);
        softmax.Add((JsonNode)new JsonObject { ["dlzka"] = length, ["y"] = Bity(x) });
        var l = Lcg(length, (uint)(1600 + length), 12f);
        var lse = Kernels.LogSumExp(l);
        Kernels.LogSoftmax(l);
        logSoftmax.Add((JsonNode)new JsonObject
        {
            ["dlzka"] = length, ["y"] = Bity(l), ["lse"] = BitConverter.DoubleToUInt64Bits(lse).ToString(CultureInfo.InvariantCulture),
        });
    }

    // e^x ako Vector256.Exp (log-softmax) – aj hranice a zvláštne hodnoty
    float[] exps =
    [
        0f, -0f, 1f, -1f, 0.5f, -0.25f, 10f, -10f, -20.5f, -50f, -86.9f, -87f, -87.5f, -100f, -103.9f, -103.98f, -104f, -150f, 87f, 88.7f,
        88.73f, 89f, 1e-8f, -1e-30f, float.NegativeInfinity, float.PositiveInfinity, float.NaN, float.Epsilon, -3.4e38f, 3.4e38f,
        .. Lcg(34, 1700, 40f),
    ];
    var expOut = new float[exps.Length];
    Span<float> chunk = stackalloc float[8];
    for (var i = 0; i < exps.Length; i += 8)
    {
        chunk.Clear();
        exps.AsSpan(i, Math.Min(8, exps.Length - i)).CopyTo(chunk);
        var e = Vector256.Exp(Vector256.Create<float>(chunk));
        for (var k = 0; k < 8 && i + k < exps.Length; k++)
        {
            expOut[i + k] = e[k];
        }
    }

    var act = Lcg(40, 1800, 8f);
    var silu = (float[])act.Clone();
    Kernels.Silu(silu);
    var relu = (float[])act.Clone();
    Kernels.Relu(relu);

    // malé modely: prvý krok (logity), kľúče krížovej pozornosti prvej vrstvy, greedy a lúč
    var modely = new JsonArray();
    foreach (var name in new[] { "mala-int8.iris", "mala-f32.iris" })
    {
        using var file = ModelFile.Load(Path.Combine(dir, name));
        var translator = Translator.Load(file);
        var source = translator.Tokenizer.Encode("The film premiere is tonight.");
        var encoded = translator.Model.Encode(source);
        var session = translator.Model.StartDecoding(encoded, 1);
        var logits = session.Step([translator.Model.Config.DecoderStartId]);
        var sentences = new JsonArray();
        foreach (var text in new[] { "The film premiere is tonight.", "IRIS <film> festival", ">> Доброе утро.", "", "night night night" })
        {
            var greedy = translator.RunModel(text, 1);
            var beam = translator.RunModel(text);
            sentences.Add((JsonNode)new JsonObject
            {
                ["text"] = text,
                ["greedy"] = new JsonObject { ["ids"] = Cisla(greedy.OutputIds), ["skore"] = BitConverter.SingleToUInt32Bits(greedy.Score) },
                ["luc"] = new JsonObject { ["ids"] = Cisla(beam.OutputIds), ["skore"] = BitConverter.SingleToUInt32Bits(beam.Score) },
            });
        }

        modely.Add((JsonNode)new JsonObject
        {
            ["subor"] = name, ["kluce"] = Bity(encoded.Keys[0]), ["logity"] = Bity(logits), ["vety"] = sentences,
        });
    }

    Zapis(output, new JsonObject
    {
        ["info"] = info, ["linear"] = linear, ["dot"] = dot, ["layer_norm"] = layerNorm, ["softmax"] = softmax, ["log_softmax"] = logSoftmax,
        ["exp"] = new JsonObject { ["x"] = Bity(exps), ["y"] = Bity(expOut) },
        ["silu"] = Bity(silu), ["relu"] = Bity(relu), ["aktivacie_x"] = Bity(act),
        ["pozicie"] = Bity(MarianModel.Positions(12, 44)), ["modely"] = modely,
    });
    Console.Error.WriteLine($"{output}: aritmetika {(a ? "A" : "B")} ({VectorPath.Name})");
    return 0;
}

static bool RowKernelsSupported() => Avx2.IsSupported && Fma.IsSupported;

// celočíselný generátor (LCG): tie isté čísla v každom jazyku, bez libm
static float[] Lcg(int n, uint seed, float scale)
{
    var x = new float[n];
    var s = seed;
    for (var i = 0; i < n; i++)
    {
        s = s * 1664525u + 1013904223u;
        x[i] = ((int)(s >> 8) - (1 << 23)) / (float)(1 << 23) * scale;
    }

    return x;
}

// matica váh: float32 z Lcg, alebo int8 (−127 … 127 z Lcg) s mierkami z Lcg
static Matrix Matica(bool int8, int rows, int columns, uint seed)
{
    if (!int8)
    {
        return Matrix.FromFloats(Lcg(rows * columns, seed, 0.4f), rows, columns);
    }

    var values = new sbyte[rows * columns];
    var s = seed;
    for (var i = 0; i < values.Length; i++)
    {
        s = s * 1664525u + 1013904223u;
        values[i] = (sbyte)((int)((s >> 8) % 255) - 127);
    }

    var scales = Lcg(rows, seed + 77, 0.01f).Select(v => Math.Abs(v) + 0.001f).ToArray();
    return Matrix.FromInt8(values, scales, rows, columns);
}

static JsonArray Cisla(IEnumerable<int> values) => new([.. values.Select(v => (JsonNode)v)]);

static JsonArray Bity(IEnumerable<float> values) => new([.. values.Select(v => (JsonNode)BitConverter.SingleToUInt32Bits(v))]);

static string Sha(byte[] data) => Convert.ToHexStringLower(SHA256.HashData(data));

static void Zapis(string path, JsonNode node) => File.WriteAllText(path, node.ToJsonString(new JsonSerializerOptions
{
    WriteIndented = false, Encoder = JavaScriptEncoder.UnsafeRelaxedJsonEscaping,
}) + "\n");
