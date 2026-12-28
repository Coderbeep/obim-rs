// Generated from Obim's MIME lookup and editor handling modes.
// Check with node scripts/reference/obim-file-types.cjs /path/to/obim
use super::FileType;
pub(super) fn classify(extension: &str) -> FileType {
    match extension {
        "markdown" | "md" | "mkd" => FileType::Markdown,
        "avif" | "bmp" | "dib" | "gif" | "ico" | "jpe" | "jpeg" | "jpg" | "png" | "svg"
        | "svgz" | "webp" => FileType::Image,
        "pdf" => FileType::Pdf,
        "geojson" | "gltf" | "ipynb" | "json" | "jsonld" | "jsonml" | "map" | "webapp"
        | "webmanifest" => FileType::Json,
        "1km" | "3dml" | "aml" | "appcache" | "asm" | "atom" | "atomcat" | "atomdeleted"
        | "atomsvc" | "bash" | "bdo" | "bmml" | "c" | "cc" | "ccxml" | "cdfx" | "cdxml"
        | "coffee" | "conf" | "cpl" | "cpp" | "csl" | "css" | "csv" | "cts" | "curl" | "cxx"
        | "dae" | "davmount" | "dbk" | "dcmp" | "dcurl" | "dd2" | "ddf" | "def" | "dic" | "dsc"
        | "dtb" | "dwd" | "emma" | "emotionml" | "es3" | "et3" | "etx" | "f" | "f77" | "f90"
        | "fdt" | "fish" | "flx" | "fly" | "fo" | "for" | "ged" | "gml" | "go" | "gpx" | "gql"
        | "graphql" | "grxml" | "gv" | "h" | "hal" | "hbs" | "held" | "hh" | "htc" | "htm"
        | "html" | "ics" | "ifb" | "in" | "ini" | "ink" | "inkml" | "irp" | "its" | "jad"
        | "jade" | "java" | "js" | "json5" | "jsonc" | "jsx" | "kml" | "lasxml" | "lbe"
        | "less" | "lgr" | "link66" | "list" | "litcoffee" | "log" | "lostxml" | "lua" | "mads"
        | "maei" | "man" | "manifest" | "mathml" | "mcurl" | "mdx" | "me" | "meta4"
        | "metalink" | "mets" | "mjs" | "mml" | "mods" | "mpd" | "mpf" | "mpkg" | "mpp"
        | "mrcx" | "ms" | "mscml" | "mts" | "musd" | "musicxml" | "mxml" | "n3" | "ncx" | "nfo"
        | "obgx" | "omdoc" | "opf" | "opml" | "osfpvg" | "osm" | "owl" | "p" | "pas" | "pde"
        | "pls" | "provx" | "pskcxml" | "py" | "pyw" | "rapd" | "rdf" | "relo" | "res" | "rif"
        | "rl" | "rld" | "rng" | "roff" | "rs" | "rsat" | "rsd" | "rsheet" | "rss" | "rtx"
        | "rusd" | "s" | "sass" | "sbml" | "scss" | "scurl" | "sdkd" | "sdkm" | "senmlx"
        | "sensmlx" | "sfv" | "sgm" | "sgml" | "sh" | "shex" | "shf" | "shtml" | "slim" | "slm"
        | "sls" | "smi" | "smil" | "spdx" | "spot" | "sql" | "sru" | "srx" | "ssdl" | "ssml"
        | "stpx" | "styl" | "stylus" | "sub" | "swidtag" | "t" | "td" | "tei" | "teicorpus"
        | "text" | "tfi" | "toml" | "tr" | "ts" | "tsv" | "tsx" | "ttl" | "ttml" | "txt" | "uo"
        | "uoml" | "uri" | "uris" | "urls" | "uu" | "uvt" | "uvvt" | "vcard" | "vcf" | "vcs"
        | "vtt" | "vxml" | "wadl" | "wbs" | "wgsl" | "wif" | "wml" | "wmls" | "wsdl"
        | "wspolicy" | "x3d" | "x3dz" | "xaml" | "xav" | "xca" | "xcs" | "xdcf" | "xdf" | "xdm"
        | "xdp" | "xdssc" | "xel" | "xenc" | "xer" | "xht" | "xhtm" | "xhtml" | "xhvml" | "xlf"
        | "xml" | "xns" | "xop" | "xpl" | "xsd" | "xsf" | "xsl" | "xslt" | "xsm" | "xspf"
        | "xul" | "xvm" | "xvml" | "yaml" | "yin" | "yml" | "ymp" | "zaz" | "zmm" | "zsh" => {
            FileType::Text
        }
        _ => FileType::External,
    }
}
