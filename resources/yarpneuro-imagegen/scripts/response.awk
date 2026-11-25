# Extract the first image_generation_call result from a Responses JSON document.
BEGIN { pos = 1; depth = 0 }
{ src = src $0 "\n" }
function bad() { failed = 1; exit 1 }
function ws( c) { while (pos <= length(src)) { c = substr(src,pos,1); if (c != " " && c != "\t" && c != "\r" && c != "\n") break; pos++ } }
function hexval(c) { c = tolower(c); return index("0123456789abcdef", c) - 1 }
function str( start,q,n,back,raw,candidate,c,e,h,num,out,i) {
    if (substr(src,pos++,1) != "\"") bad()
    start = pos
    while (1) {
        q = index(substr(src,pos), "\"")
        if (!q) bad()
        q += pos - 1; back = 0
        for (n = q - 1; n >= start && substr(src,n,1) == "\\"; n--) back++
        if (back % 2 == 0) break
        pos = q + 1
    }
    raw = substr(src,start,q-start); pos = q + 1
    if (raw ~ /[[:cntrl:]]/) bad()
    if (index(raw,"\\") == 0) return raw
    candidate = raw; gsub(/\\\//, "/", candidate)
    if (index(candidate,"\\") == 0) return candidate
    out = ""
    for (i = 1; i <= length(raw); i++) {
        c = substr(raw,i,1)
        if (c != "\\") { out = out c; continue }
        e = substr(raw,++i,1)
        if (e == "\"" || e == "\\" || e == "/") out = out e
        else if (e ~ /^[bfnrt]$/) out = out "?"
        else if (e == "u") {
            h = substr(raw,i+1,4)
            if (h !~ /^[0-9a-fA-F][0-9a-fA-F][0-9a-fA-F][0-9a-fA-F]$/) bad()
            num = 0
            for (n = 1; n <= 4; n++) num = num * 16 + hexval(substr(h,n,1))
            out = out (num > 0 && num < 128 ? sprintf("%c",num) : "?"); i += 4
        } else bad()
    }
    return out
}
function obj(ctx, key,child,item_type,item_result) {
    if (++depth > 128) bad()
    pos++; ws()
    if (substr(src,pos,1) != "}") while (1) {
        ws(); key = str(); ws(); if (substr(src,pos++,1) != ":") bad()
        child = ctx == "root" && key == "output" ? "output" : ""
        val(child)
        if (ctx == "item" && key == "type" && kind == "string") item_type = value
        if (ctx == "item" && key == "result" && kind == "string") item_result = value
        ws(); if (substr(src,pos,1) == "}") break
        if (substr(src,pos++,1) != ",") bad()
    }
    if (ctx == "item" && item_type == "image_generation_call" && item_result != "" && image == "") image = item_result
    pos++; depth--; kind = "object"
}
function arr(ctx, child) {
    if (++depth > 128) bad()
    pos++; ws(); child = ctx == "output" ? "item" : ""
    if (substr(src,pos,1) != "]") while (1) {
        val(child); ws(); if (substr(src,pos,1) == "]") break
        if (substr(src,pos++,1) != ",") bad()
    }
    pos++; depth--; kind = "array"
}
function val(ctx, c,start,t) {
    ws(); c = substr(src,pos,1)
    if (c == "{") { obj(ctx); return }
    if (c == "[") { arr(ctx); return }
    if (c == "\"") { value = str(); kind = "string"; return }
    start = pos
    while (pos <= length(src) && substr(src,pos,1) ~ /^[0-9A-Za-z.+-]$/) pos++
    t = substr(src,start,pos-start)
    if (t != "true" && t != "false" && t != "null" && t !~ /^-?(0|[1-9][0-9]*)(\.[0-9]+)?([eE][+-]?[0-9]+)?$/) bad()
    value = t; kind = "scalar"
}
END {
    if (failed) exit 1
    val("root"); if (kind != "object") exit 1
    ws(); if (pos <= length(src) || image == "" || image ~ /[^A-Za-z0-9+\/=]/) exit 1
    printf "%s", image
}
