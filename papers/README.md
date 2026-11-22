# Paper archive

The PDFs are **not in git**: most are publisher, arXiv or author copies that we may read but not redistribute. Instead, `manifest.tsv` pins every paper by slug, sha256, size and source URL. To get the identical archive, run:

```sh
scripts/fetch-papers.sh   # downloads missing PDFs into papers/ and verifies each sha256
```

Manifest rows marked `manual` have no public direct download. They were obtained by hand: Chu et al. 2009, Hölldobler et al. 2010, Pipatsrisawat & Darwiche 2011, CCAnr 2015, and CUD@SAT 2015 (author draft). Fetch them via your library access and save them under the slug shown; the script then verifies them. A `MISMATCH` means the upstream file changed, for example a newer arXiv version. The notes cite the pinned version.

## Layout

- `<YYYY-firstauthor-keyword>.pdf` (gitignored): the year is the publication or preprint year. The area reports note when conference and proceedings years differ.
- `notes/<slug>.md` (committed): notes on core papers. Sections: Citation, Problem, Method, Claims, Evidence & setup, Limitations / caveats, Relevance to this project, Reproduction idea.
- `bib/cpu.bib`, `bib/gpu.bib` (committed): BibTeX, keyed by slug.
- `manifest.tsv` (committed): slug, sha256, bytes, source.
- Indexes and syntheses: [`docs/literature/`](../docs/literature/README.md).

## Adding a paper

1. Download it to `papers/<slug>.pdf`.
2. Add a manifest row with its sha256, size and the URL you used (`sha256sum`, `stat -c %s`).
3. Add a BibTeX entry and an index row in the matching area report.
4. For a core paper, also write a note.

Mark anything you did not read as `[unverified]`.

## Referenced papers without a local copy

- Lynce and Marques-Silva, *Probing-Based Preprocessing Techniques for Propositional Satisfiability* (ICTAI 2003): [publisher page](https://www.computer.org/csdl/proceedings-article/ictai/2003/20380105/12OmNBNM8Ox); no public PDF located. [unverified]
- Van Gelder, *Toward leaner binary-clause reasoning in a satisfiability solver* (2005): [publisher page](https://link.springer.com/article/10.1007/s10472-005-0433-5); no public PDF located. [unverified]
