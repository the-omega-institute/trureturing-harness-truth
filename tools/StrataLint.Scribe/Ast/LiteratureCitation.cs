using StrataLint.Engine;

namespace StrataLint.Scribe;

public sealed record LiteratureCitation
{
    private LiteratureCitation(string authors, int year, string title, Doi? doi, Uri? url)
    {
        Authors = authors;
        Year = year;
        Title = title;
        Doi = doi;
        Url = url;
    }

    public string Authors { get; }

    public int Year { get; }

    public string Title { get; }

    public Doi? Doi { get; }

    public Uri? Url { get; }
}
