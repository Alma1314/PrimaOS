/* See dyn_core.h for the frozen bounded dynamic-linking contract. */
#include "dyn_core.h"

const char dyn_expected_interp[] = "/lib/prima-ld.so";

/* ELF64 constants kept local; this file is freestanding on both targets. */
#define ET_DYN 3
#define EM_X86_64 62
#define PT_LOAD 1
#define PT_DYNAMIC 2
#define PT_INTERP 3
#define PT_TLS 7

#define DT_NULL 0
#define DT_NEEDED 1
#define DT_PLTRELSZ 2
#define DT_HASH 4
#define DT_STRTAB 5
#define DT_SYMTAB 6
#define DT_RELA 7
#define DT_RELASZ 8
#define DT_RELAENT 9
#define DT_STRSZ 10
#define DT_SYMENT 11
#define DT_INIT 12
#define DT_SONAME 14
#define DT_PLTREL 20
#define DT_JMPREL 23
#define DT_INIT_ARRAY 25
#define DT_INIT_ARRAYSZ 27
#define DT_GNU_HASH 0x6ffffef5ull

#define R_X86_64_NONE 0
#define R_X86_64_64 1
#define R_X86_64_GLOB_DAT 6
#define R_X86_64_JUMP_SLOT 7
#define R_X86_64_RELATIVE 8
#define R_X86_64_TPOFF64 18
#define R_X86_64_TPOFF32 23

#define STT_TLS 6
#define STB_GLOBAL 1
#define STB_WEAK 2
#define SHN_UNDEF 0

#define EHDR_LEN 64u
#define PHDR_LEN 56u
#define DYNAMIC_LEN 16u
#define SYM_LEN 24u
#define RELA_LEN 24u
#define DYN_LIMIT 0x10000000ull

static u16 rd16(const u8 *p) { return (u16)(p[0] | ((u16)p[1] << 8)); }
static u32 rd32(const u8 *p) {
    return (u32)p[0] | ((u32)p[1] << 8) | ((u32)p[2] << 16) | ((u32)p[3] << 24);
}
static u64 rd64(const u8 *p) {
    return (u64)rd32(p) | ((u64)rd32(p + 4) << 32);
}
static void wr32(void *at, u32 v) {
    u8 *p = (u8 *)at;
    p[0] = (u8)v; p[1] = (u8)(v >> 8); p[2] = (u8)(v >> 16); p[3] = (u8)(v >> 24);
}
static void wr64(void *at, u64 v) {
    u8 *p = (u8 *)at;
    for (unsigned i = 0; i < 8; i++) p[i] = (u8)(v >> (8 * i));
}
static int bytes_equal(const u8 *a, const u8 *b, u64 n) {
    for (u64 i = 0; i < n; i++) if (a[i] != b[i]) return 0;
    return 1;
}
static u64 cstr_len(const char *s) {
    u64 n = 0;
    while (s[n]) n++;
    return n;
}
/* Compare C string `a` against `b[0..n)` expecting b to contain a NUL. */
static int cstr_equal_n(const char *a, const u8 *b, u64 n) {
    u64 i = 0;
    while (a[i] && i < n && a[i] == (char)b[i]) i++;
    return a[i] == 0 && i < n && b[i] == 0;
}
static u64 align_down(u64 x, u64 a) { return x & ~(a - 1); }
static u64 align_up(u64 x, u64 a) { return (x + a - 1) & ~(a - 1); }
static int add_ok(u64 a, u64 b, u64 *out) {
    if (a > ~0ull - b) return 0;
    *out = a + b;
    return 1;
}
static void zero_bytes(void *at, u64 n) {
    u8 *p = (u8 *)at;
    for (u64 i = 0; i < n; i++) p[i] = 0;
}
static void copy_bytes(void *dst, const void *src, u64 n) {
    u8 *d = (u8 *)dst;
    const u8 *s = (const u8 *)src;
    for (u64 i = 0; i < n; i++) d[i] = s[i];
}

struct dyn_load {
    const u8 *bytes;
    u64 len;
    const char *name;
    u64 base;
    u64 arena;
    u64 tls_vaddr, tls_filesz, tls_memsz, tls_align;
    i64 tls_tp_off;
    u64 strtab, strsz, symtab, syment;
    u64 hash, gnu_hash;
    u64 rela, relasz, jmprel, pltrelsz;
    u64 init, init_array, init_arraysz;
    u64 sym_count;
    u64 dyn_va, dyn_sz;
    struct { u64 start, end, offset, filesz; u32 flags; } ranges[8];
    unsigned range_count;
};

struct dyn_state {
    const struct dyn_platform *p;
    const struct dyn_file *files;
    unsigned file_count;
    struct dyn_load mods[DYN_MAX_LOAD];
    unsigned mod_count;
};

/* A numeric address inside an arena may be a hole or another module. */
static int in_segment(const struct dyn_load *m, u64 at, u64 len, u32 flag) {
    u64 end;
    if (!add_ok(at, len, &end)) return 0;
    for (unsigned i = 0; i < m->range_count; i++) {
        if ((m->ranges[i].flags & flag) && at >= m->ranges[i].start
            && end <= m->ranges[i].end) return 1;
    }
    return 0;
}

static int file_backed(const struct dyn_load *m, u64 va, u64 offset, u64 len) {
    for (unsigned i = 0; i < m->range_count; i++) {
        if (va < m->ranges[i].start) continue;
        u64 delta = va - m->ranges[i].start;
        if (delta <= m->ranges[i].filesz && len <= m->ranges[i].filesz - delta
            && offset == m->ranges[i].offset + delta) return 1;
    }
    return 0;
}

static int in_module(const struct dyn_load *m, u64 at, u64 len) {
    return in_segment(m, at, len, 4); /* PF_R */
}

static int symbol_count(struct dyn_load *m) {
    if (m->hash) {
        if (!in_module(m, m->hash, 8)) return 0;
        const u8 *h = (const u8 *)m->hash;
        m->sym_count = rd32(h + 4);
        return m->sym_count > 0 && m->sym_count <= 4096;
    }
    if (m->gnu_hash) {
        if (!in_module(m, m->gnu_hash, 16)) return 0;
        const u8 *g = (const u8 *)m->gnu_hash;
        u32 nbuckets = rd32(g), symoffset = rd32(g + 4), bloom_size = rd32(g + 8);
        u64 hdr = 16 + (u64)bloom_size * 8;
        if (nbuckets == 0 || bloom_size == 0 || nbuckets > 4096 || bloom_size > 1024)
            return 0;
        u64 buckets;
        if (!add_ok(m->gnu_hash, hdr, &buckets)
            || !in_module(m, buckets, (u64)nbuckets * 4))
            return 0;
        u32 max = 0;
        for (u32 i = 0; i < nbuckets; i++) {
            u32 v = rd32((const u8 *)(buckets + (u64)i * 4));
            if (v > max) max = v;
        }
        if (max < symoffset) {
            m->sym_count = symoffset ? symoffset : 1;
            return m->sym_count <= 4096;
        }
        u64 chain = buckets + (u64)nbuckets * 4;
        u32 idx = max;
        for (unsigned guard = 0; guard < 4096; guard++, idx++) {
            u64 at;
            if (!add_ok(chain, (u64)(idx - symoffset) * 4, &at)
                || !in_module(m, at, 4))
                return 0;
            if (rd32((const u8 *)at) & 1) {
                m->sym_count = (u64)idx + 1;
                return m->sym_count <= 4096;
            }
        }
        return 0;
    }
    return 0;
}

static long decode_dynamic(struct dyn_load *m) {
    if ((m->dyn_sz % DYNAMIC_LEN) != 0 || m->dyn_sz == 0
        || !in_module(m, m->dyn_va, m->dyn_sz))
        return DYN_ERR_ELF;
    const u8 *p = (const u8 *)m->dyn_va;
    u64 rela = 0, relasz = 0, relaent = RELA_LEN, jmprel = 0, pltrelsz = 0;
    u64 pltrel = 0;
    for (u64 off = 0; off < m->dyn_sz; off += DYNAMIC_LEN) {
        u64 tag = rd64(p + off), val = rd64(p + off + 8);
        if (tag == DT_NULL) break;
        switch (tag) {
        case DT_STRTAB: m->strtab = m->base + val; break;
        case DT_STRSZ: m->strsz = val; break;
        case DT_SYMTAB: m->symtab = m->base + val; break;
        case DT_SYMENT: m->syment = val; break;
        case DT_HASH: m->hash = m->base + val; break;
        case DT_GNU_HASH: m->gnu_hash = m->base + val; break;
        case DT_RELA: rela = m->base + val; break;
        case DT_RELASZ: relasz = val; break;
        case DT_RELAENT: relaent = val; break;
        case DT_JMPREL: jmprel = m->base + val; break;
        case DT_PLTRELSZ: pltrelsz = val; break;
        case DT_PLTREL: pltrel = val; break;
        case DT_INIT: m->init = val ? m->base + val : 0; break;
        case DT_INIT_ARRAY: m->init_array = val ? m->base + val : 0; break;
        case DT_INIT_ARRAYSZ: m->init_arraysz = val; break;
        default: break;
        }
    }
    if (!m->strtab || m->strsz == 0 || m->strsz > 0x1000000ull
        || !in_module(m, m->strtab, m->strsz)
        || !m->symtab || m->syment != SYM_LEN
        || (rela && (relaent != RELA_LEN || !in_module(m, rela, relasz)))
        || (jmprel && (pltrel != 7 || !in_module(m, jmprel, pltrelsz)))
        || (m->init_array
            && (!in_module(m, m->init_array, m->init_arraysz)
                || m->init_arraysz % 8 != 0)))
        return DYN_ERR_ELF;
    if (!symbol_count(m)) return DYN_ERR_ELF;
    if (!in_module(m, m->symtab, m->sym_count * SYM_LEN)) return DYN_ERR_ELF;
    m->rela = rela; m->relasz = relasz; m->jmprel = jmprel; m->pltrelsz = pltrelsz;
    return DYN_OK;
}

static long load_module(struct dyn_state *s, unsigned file_index,
                        u64 arena, u64 base) {
    if (s->mod_count >= DYN_MAX_LOAD) return DYN_ERR_DEP;
    struct dyn_load *m = &s->mods[s->mod_count];
    for (unsigned i = 0; i < sizeof(*m); i++) ((u8 *)m)[i] = 0;
    const u8 *b = s->files[file_index].bytes;
    u64 len = s->files[file_index].len;
    m->bytes = b; m->len = len; m->name = s->files[file_index].name;
    m->base = base; m->arena = arena;
    if (len < EHDR_LEN || len > 0x10000000ull) return DYN_ERR_ELF;
    if (b[0] != 0x7f || b[1] != 'E' || b[2] != 'L' || b[3] != 'F'
        || b[4] != 2 || b[5] != 1 || b[6] != 1)
        return DYN_ERR_ELF;
    if (rd16(b + 16) != ET_DYN || rd16(b + 18) != EM_X86_64) return DYN_ERR_ELF;
    u64 entry = rd64(b + 24);
    u64 phoff = rd64(b + 32);
    u16 phent = rd16(b + 54);
    u16 phnum = rd16(b + 56);
    if (phent != PHDR_LEN || phnum == 0 || phnum > 32) return DYN_ERR_ELF;
    u64 ph_end;
    if (!add_ok(phoff, (u64)phnum * PHDR_LEN, &ph_end) || ph_end > len)
        return DYN_ERR_ELF;
    int has_interp = 0, executable_entry = 0, mapped = 0;
    u64 prev_end = 0, dyn_off = 0, tls_off = 0;
    for (u16 i = 0; i < phnum; i++) {
        const u8 *ph = b + phoff + (u64)i * PHDR_LEN;
        u32 type = rd32(ph), flags = rd32(ph + 4);
        u64 off = rd64(ph + 8), vaddr = rd64(ph + 16);
        u64 filesz = rd64(ph + 32), memsz = rd64(ph + 40), align = rd64(ph + 48);
        if (type == PT_INTERP) {
            if (file_index != 0 || has_interp) return DYN_ERR_INTERP;
            if (filesz < 2 || filesz > 128 || off > len || filesz > len - off)
                return DYN_ERR_INTERP;
            const u8 *want = (const u8 *)dyn_expected_interp;
            u64 wlen = cstr_len(dyn_expected_interp) + 1;
            if (filesz != wlen || !bytes_equal(b + off, want, wlen))
                return DYN_ERR_INTERP;
            has_interp = 1;
        } else if (type == PT_DYNAMIC) {
            if (m->dyn_sz || filesz == 0 || filesz % DYNAMIC_LEN != 0 || filesz > 0x10000)
                return DYN_ERR_ELF;
            dyn_off = off;
            m->dyn_va = base + vaddr;
            m->dyn_sz = filesz;
        } else if (type == PT_TLS) {
            if (filesz > memsz || memsz > 0x10000 || align > 4096
                || (align != 0 && (align & (align - 1)) != 0))
                return DYN_ERR_ELF;
            tls_off = off;
            m->tls_vaddr = vaddr; m->tls_filesz = filesz;
            m->tls_memsz = memsz; m->tls_align = align ? align : 1;
        } else if (type == PT_LOAD) {
            if (m->range_count == 8 || memsz == 0 || filesz > memsz || memsz > 0x1000000ull
                || off > len || filesz > len - off)
                return DYN_ERR_ELF;
            if ((flags & 2) && (flags & 1)) return DYN_ERR_ELF; /* W^X */
            if (vaddr >= DYN_LIMIT / 2 || memsz > DYN_LIMIT / 2 - vaddr)
                return DYN_ERR_RANGE;
            if ((flags & 1) && entry >= vaddr && entry - vaddr < filesz) executable_entry = 1;
            u64 start = align_down(base + vaddr, DYN_PAGE);
            u64 end = align_up(base + vaddr + memsz, DYN_PAGE);
            if (end <= start || end > arena + DYN_LIMIT / 2) return DYN_ERR_RANGE;
            if (mapped && start < prev_end) return DYN_ERR_ELF;
            if (s->p->map(s->p->ctx, start, end - start) != 0) return DYN_ERR_MAP;
            copy_bytes((void *)(base + vaddr), b + off, filesz);
            if (memsz > filesz) zero_bytes((void *)(base + vaddr + filesz), memsz - filesz);
            int prot = 0;
            if (flags & 4) prot |= DYN_PROT_READ;
            if (flags & 2) prot |= DYN_PROT_WRITE;
            if (flags & 1) prot |= DYN_PROT_EXEC;
            if (s->p->protect(s->p->ctx, start, end - start, prot) != 0)
                return DYN_ERR_MAP;
            unsigned slot = m->range_count++;
            m->ranges[slot].start = base + vaddr;
            m->ranges[slot].end = base + vaddr + memsz;
            m->ranges[slot].flags = flags;
            m->ranges[slot].offset = off;
            m->ranges[slot].filesz = filesz;
            prev_end = end;
            mapped = 1;
        }
    }
    if (!mapped || !m->dyn_va || entry >= DYN_LIMIT / 2) return DYN_ERR_ELF;
    if (file_index == 0 && (!entry || !executable_entry)) return DYN_ERR_ELF;
    if (file_index == 0 && !has_interp) return DYN_ERR_INTERP;
    if (!file_backed(m, m->dyn_va, dyn_off, m->dyn_sz)) return DYN_ERR_ELF;
    if (m->tls_filesz && (!in_module(m, base + m->tls_vaddr, m->tls_filesz)
        || !file_backed(m, base + m->tls_vaddr, tls_off, m->tls_filesz)))
        return DYN_ERR_TLS;
    s->mod_count++;
    return decode_dynamic(m);
}

struct dyn_symbol {
    u64 value;
    u8 info;
    int module;
};

static int symbol_lookup(struct dyn_state *s, const char *name,
                         struct dyn_symbol *out) {
    for (unsigned mi = 0; mi < s->mod_count; mi++) {
        struct dyn_load *m = &s->mods[mi];
        for (u64 i = 0; i < m->sym_count; i++) {
            const u8 *e = (const u8 *)(m->symtab + i * SYM_LEN);
            u32 st_name = rd32(e);
            u8 info = e[4];
            u16 shndx = rd16(e + 6);
            if (st_name == 0 || st_name >= m->strsz || shndx == SHN_UNDEF) continue;
            if ((info >> 4) != STB_GLOBAL && (info >> 4) != STB_WEAK) continue;
            if (!cstr_equal_n(name, (const u8 *)(m->strtab + st_name),
                              m->strsz - st_name))
                continue;
            out->value = rd64(e + 8);
            out->info = info;
            out->module = (int)mi;
            return 1;
        }
    }
    return 0;
}

static long apply_rela(struct dyn_state *s, struct dyn_load *m, u64 table, u64 size) {
    if (size == 0) return DYN_OK;
    if (!in_module(m, table, size) || size % RELA_LEN != 0) return DYN_ERR_RELOC;
    const u8 *rel = (const u8 *)table;
    for (u64 off = 0; off < size; off += RELA_LEN) {
        const u8 *e = rel + off;
        u64 where = m->base + rd64(e), info = rd64(e + 8), addend = rd64(e + 16);
        u32 type = (u32)info, symidx = (u32)(info >> 32);
        if (type == R_X86_64_NONE) continue;
        if (!in_segment(m, where, type == R_X86_64_TPOFF32 ? 4 : 8, 2)) return DYN_ERR_RELOC;
        if (type == R_X86_64_RELATIVE) {
            wr64((void *)where, m->base + addend);
            continue;
        }
        if (symidx == 0 || symidx >= m->sym_count) return DYN_ERR_RELOC;
        const u8 *sym = (const u8 *)(m->symtab + (u64)symidx * SYM_LEN);
        u32 st_name = rd32(sym);
        u8 st_info = sym[4];
        if (st_name >= m->strsz) return DYN_ERR_RELOC;
        const char *name = (const char *)(m->strtab + st_name);
        u64 remaining = m->strsz - st_name;
        while (remaining && name[remaining - 1] != 0) remaining--;
        if (!remaining) return DYN_ERR_SYMBOL;
        struct dyn_symbol found;
        int resolved = symbol_lookup(s, name, &found);
        if (!resolved) {
            if ((st_info >> 4) == STB_WEAK) {
                if (type == R_X86_64_JUMP_SLOT || type == R_X86_64_GLOB_DAT
                    || type == R_X86_64_64)
                    wr64((void *)where, 0);
                else return DYN_ERR_RELOC;
                continue;
            }
            return DYN_ERR_SYMBOL;
        }
        if (type == R_X86_64_TPOFF64 || type == R_X86_64_TPOFF32) {
            if ((found.info & 0xf) != STT_TLS) return DYN_ERR_RELOC;
            struct dyn_load *tm = &s->mods[found.module];
            if (found.value >= tm->tls_memsz) return DYN_ERR_TLS;
            i64 value = tm->tls_tp_off + (i64)found.value + (i64)addend;
            if (type == R_X86_64_TPOFF64) wr64((void *)where, (u64)value);
            else wr32((void *)where, (u32)value);
        } else if (type == R_X86_64_GLOB_DAT || type == R_X86_64_JUMP_SLOT
                   || type == R_X86_64_64) {
            struct dyn_load *tm = &s->mods[found.module];
            wr64((void *)where, tm->base + found.value + addend);
        } else {
            return DYN_ERR_RELOC;
        }
    }
    return DYN_OK;
}

/* Check whether a DT_NEEDED string names an allowed whitelist entry and return
 * its file index or -1. */
static int find_dep_file(const struct dyn_file *files, unsigned count,
                         const u8 *name, u64 remaining) {
    for (unsigned f = 1; f < count; f++) {
        if (cstr_equal_n(files[f].name, name, remaining)) return (int)f;
    }
    return -1;
}

/* The frozen pair has one direct dependency and no transitive imports. */
static long load_dependencies(struct dyn_state *s, unsigned index) {
    struct dyn_load *m = &s->mods[index];
    const u8 *p = (const u8 *)m->dyn_va;
    int needed = 0;
    for (u64 off = 0; off < m->dyn_sz; off += DYNAMIC_LEN) {
        u64 tag = rd64(p + off), val = rd64(p + off + 8);
        if (tag == DT_NULL) return needed == (index == 0) ? DYN_OK : DYN_ERR_DEP;
        if (tag != DT_NEEDED) continue;
        if (index != 0 || needed || val >= m->strsz) return DYN_ERR_DEP;
        needed = 1;
        const u8 *name = (const u8 *)(m->strtab + val);
        u64 remaining = m->strsz - val;
        u64 len = 0;
        while (len < remaining && name[len]) len++;
        if (len == remaining) return DYN_ERR_DEP;
        int file = find_dep_file(s->files, s->file_count, name, remaining);
        if (file < 0) return DYN_ERR_DEP;
        int loaded = 0;
        for (unsigned k = 0; k < s->mod_count; k++) {
            if (cstr_equal_n(s->files[file].name,
                             (const u8 *)s->mods[k].name,
                             cstr_len(s->mods[k].name) + 1))
                loaded = 1;
        }
        if (loaded) continue;
        if (s->mod_count >= DYN_MAX_LOAD) return DYN_ERR_DEP;
        u64 mod_base = m->arena + 0x01000000ull * (u64)s->mod_count;
        long status = load_module(s, (unsigned)file, m->arena, mod_base);
        if (status != DYN_OK) return status;
    }
    return DYN_ERR_DEP;
}

/* Copy initial TLS images into [tp-total, tp); returns total or -1. */
static int install_tls_images(struct dyn_state *s, u64 tls_region) {
    u64 cursor = 0, max_align = 16;
    int any = 0;
    for (unsigned i = 0; i < s->mod_count; i++) {
        struct dyn_load *m = &s->mods[i];
        if (!m->tls_memsz) continue;
        any = 1;
        if (m->tls_align > max_align) max_align = m->tls_align;
    }
    if (!any) return 0;
    for (unsigned i = 0; i < s->mod_count; i++) {
        struct dyn_load *m = &s->mods[i];
        if (!m->tls_memsz) continue;
        cursor = align_up(cursor, m->tls_align);
        m->tls_tp_off = (i64)cursor; /* block start; converted below */
        cursor += align_up(m->tls_memsz, m->tls_align);
    }
    u64 total = align_up(cursor, max_align);
    if (total == 0 || total > DYN_PAGE) return -1;
    u64 base = tls_region + DYN_PAGE - total;
    zero_bytes((void *)base, total);
    for (unsigned i = 0; i < s->mod_count; i++) {
        struct dyn_load *m = &s->mods[i];
        if (!m->tls_memsz) continue;
        u64 start = (u64)m->tls_tp_off;
        copy_bytes((void *)(base + start), (const void *)(m->base + m->tls_vaddr),
                   m->tls_filesz);
        m->tls_tp_off = (i64)start - (i64)total;
    }
    return (int)total;
}

long dyn_run(const struct dyn_platform *platform,
             const struct dyn_file *files, unsigned file_count,
             u64 main_base, int argc, char **argv, int *result) {
    if (!platform || !files || !result || file_count == 0 || file_count > DYN_MAX_FILES
        || !platform->map || !platform->protect || !platform->get_tls
        || !platform->set_tls || main_base < 0x08000000ull
        || main_base > 0x68000000ull || main_base % 0x01000000ull != 0)
        return DYN_ERR_RANGE;
    struct dyn_state s;
    s.p = platform;
    s.files = files;
    s.file_count = file_count;
    s.mod_count = 0;
    for (unsigned i = 0; i < DYN_MAX_LOAD; i++) s.mods[i] = (struct dyn_load){0};

    long status = load_module(&s, 0, main_base, main_base);
    if (status != DYN_OK) return status;
    for (unsigned i = 0; i < s.mod_count; i++) {
        status = load_dependencies(&s, i);
        if (status != DYN_OK) return status;
    }

    u64 old_fs = 0;
    if (platform->get_tls(platform->ctx, &old_fs) != 0) return DYN_ERR_TLS;
    int has_tls = 0;
    for (unsigned i = 0; i < s.mod_count; i++)
        if (s.mods[i].tls_memsz) has_tls = 1;
    u64 tls_region = main_base - 0x01000000ull;
    u64 tp = 0;
    if (has_tls) {
        if (platform->map(platform->ctx, tls_region, DYN_PAGE * 2) != 0)
            return DYN_ERR_TLS;
        int total = install_tls_images(&s, tls_region);
        if (total <= 0) return DYN_ERR_TLS;
        tp = tls_region + DYN_PAGE;
        wr64((void *)tp, tp); /* %fs:0 TCB self pointer */
        if (platform->protect(platform->ctx, tls_region, DYN_PAGE * 2,
                              DYN_PROT_READ | DYN_PROT_WRITE) != 0)
            return DYN_ERR_TLS;
    }
    for (unsigned i = 0; i < s.mod_count; i++) {
        struct dyn_load *m = &s.mods[i];
        status = apply_rela(&s, m, m->rela, m->relasz);
        if (status != DYN_OK) return status;
        status = apply_rela(&s, m, m->jmprel, m->pltrelsz);
        if (status != DYN_OK) return status;
    }
    /* Validate all callbacks before switching FS or running any initializer. */
    for (unsigned i = 0; i < s.mod_count; i++) {
        struct dyn_load *m = &s.mods[i];
        if (m->init && !in_segment(m, m->init, 1, 1)) return DYN_ERR_INIT;
        for (u64 j = 0; j < m->init_arraysz / 8; j++) {
            if (!m->init_array) return DYN_ERR_INIT;
            u64 fn = rd64((const u8 *)m->init_array + j * 8);
            if (fn && !in_segment(m, fn, 1, 1)) return DYN_ERR_INIT;
        }
    }
    if (has_tls && platform->set_tls(platform->ctx, tp) != 0) return DYN_ERR_TLS;
    for (int i = (int)s.mod_count - 1; i >= 0; i--) {
        struct dyn_load *m = &s.mods[i];
        if (m->init_array && m->init_arraysz) {
            u64 count = m->init_arraysz / 8;
            for (u64 j = 0; j < count; j++) {
                u64 fn = rd64((const u8 *)m->init_array + j * 8);
                if (fn) ((void (*)(void))fn)();
            }
        }
        if (m->init) ((void (*)(void))m->init)();
    }
    struct dyn_load *main_mod = &s.mods[0];
    u64 entry_va = main_mod->base + rd64(main_mod->bytes + 24);
    int (*entry)(int, char **) = (int (*)(int, char **))entry_va;
    int value = entry(argc, argv);
    if (platform->set_tls(platform->ctx, old_fs) != 0) return DYN_ERR_TLS;
    *result = value;
    return DYN_OK;
}
