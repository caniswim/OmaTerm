/* Pango shapes one terminal grapheme at a time. Positioning between cells
 * remains the VT grid's responsibility. Cairo supplies an antialiased coverage
 * mask or the original pixels of a color emoji. */
#include <fcft/fcft.h>
#include <fontconfig/fontconfig.h>

#include <fontconfig/fcfreetype.h>
#include <pango/pangocairo.h>
#include <pango/pangofc-fontmap.h>
#include FT_TRUETYPE_TABLES_H
#include <limits.h>
#include <math.h>
#include <stdint.h>
#include <stdlib.h>

typedef struct {
  struct fcft_font *foot_faces[4];
  int cell_width;
  PangoLayout *layout;
  PangoFontDescription *faces[4];
} TextFont;

typedef struct {
  int width, height, x, y, color;
  uint8_t *rgba;
} Raster;

void mt_font_close(TextFont *font) {
  if (!font)
    return;
  if (font->layout)
    g_object_unref(font->layout);
  for (size_t i = 0; i < 4; i++) {
    if (font->foot_faces[i])
      fcft_destroy(font->foot_faces[i]);
    if (font->faces[i])
      pango_font_description_free(font->faces[i]);
  }
  free(font);
}

/* Apply mt-atlas/font.rs's OpenType precedence before rounding the row box. */
static void authored_metrics(const char *path, double px, float *metrics) {
  FT_Library library;
  if (FT_Init_FreeType(&library))
    return;
  FT_Face face;
  if (!FT_New_Face(library, path, 0, &face)) {
    const TT_HoriHeader *hhea = FT_Get_Sfnt_Table(face, ft_sfnt_hhea);
    const TT_OS2 *os2 = FT_Get_Sfnt_Table(face, ft_sfnt_os2);
    if (face->units_per_EM && hhea) {
      double up = hhea->Ascender, down = -hhea->Descender, gap = hhea->Line_Gap;
      double unit = px / face->units_per_EM;
      if (os2 && os2->version != 0xffff) {
        if ((os2->fsSelection & 128) || (!up && !down)) {
          up = os2->sTypoAscender;
          down = -os2->sTypoDescender;
          gap = os2->sTypoLineGap;
          if (!up && !down && !(os2->fsSelection & 128)) {
            up = os2->usWinAscent;
            down = os2->usWinDescent;
            gap = 0;
          }
        }
      }
      metrics[6] = up * unit;
      metrics[7] = down * unit;
      metrics[8] = gap * unit;
      const FT_UInt x = FT_Get_Char_Index(face, 'x');
      double x_height = up * 0.5;
      if (x && !FT_Load_Glyph(face, x, FT_LOAD_NO_SCALE | FT_LOAD_NO_HINTING))
        x_height = face->glyph->metrics.horiBearingY;
      metrics[4] = round(x_height * unit * 0.5);
    }
    FT_Done_Face(face);
  }
  FT_Done_FreeType(library);
}

TextFont *mt_font_open(const char *path, double px, float *metrics) {
  if (!FcInit())
    return NULL;
  int face_count = 0;
  FcPattern *pattern =
      FcFreeTypeQuery((const FcChar8 *)path, 0, NULL, &face_count);
  if (!pattern)
    return NULL;
  TextFont *font = calloc(1, sizeof(*font));
  if (!font) {
    FcPatternDestroy(pattern);
    return NULL;
  }
  font->faces[0] = pango_fc_font_description_from_pattern(pattern, FALSE);
  FcPatternDestroy(pattern);
  if (!font->faces[0]) {
    mt_font_close(font);
    return NULL;
  }
  pango_font_description_set_absolute_size(font->faces[0], px * PANGO_SCALE);
  for (int i = 1; i < 4; i++) {
    font->faces[i] = pango_font_description_copy(font->faces[0]);
    if (i & 1)
      pango_font_description_set_weight(font->faces[i], PANGO_WEIGHT_BOLD);
    if (i & 2)
      pango_font_description_set_style(font->faces[i], PANGO_STYLE_ITALIC);
  }
  PangoContext *ctx =
      pango_font_map_create_context(pango_cairo_font_map_get_default());
  pango_context_set_round_glyph_positions(ctx, FALSE);
  /* Match the reference alpha-coverage atlas. This surface will be sampled
   * at arbitrary animation offsets, so LCD subpixel color fringing is invalid.
   */
  cairo_font_options_t *opts = cairo_font_options_create();
  cairo_font_options_set_antialias(opts, CAIRO_ANTIALIAS_GRAY);
  pango_cairo_context_set_font_options(ctx, opts);
  cairo_font_options_destroy(opts);
  font->layout = pango_layout_new(ctx);
  pango_layout_set_auto_dir(font->layout, FALSE);
  pango_layout_set_single_paragraph_mode(font->layout, TRUE);
  pango_layout_set_font_description(font->layout, font->faces[0]);
  pango_layout_set_text(font->layout, "M", 1);
  PangoRectangle logical;
  pango_layout_get_extents(font->layout, NULL, &logical);
  metrics[0] = (float)(px * 0.60);
  metrics[1] = ceilf((float)logical.height / PANGO_SCALE);
  metrics[2] =
      roundf((float)pango_layout_get_baseline(font->layout) / PANGO_SCALE);
  PangoFontMetrics *fm = pango_context_get_metrics(ctx, font->faces[0], NULL);
  metrics[3] =
      (float)pango_font_metrics_get_underline_position(fm) / PANGO_SCALE;
  metrics[4] =
      (float)pango_font_metrics_get_strikethrough_position(fm) / PANGO_SCALE;
  metrics[5] =
      fmaxf(1.0f, roundf((float)pango_font_metrics_get_underline_thickness(fm) /
                         PANGO_SCALE));
  metrics[6] = (float)pango_font_metrics_get_ascent(fm) / PANGO_SCALE;
  metrics[7] = (float)pango_font_metrics_get_descent(fm) / PANGO_SCALE;
  metrics[8] = metrics[1] - metrics[6] - metrics[7];
  authored_metrics(path, px, metrics);
  pango_font_metrics_unref(fm);
  g_object_unref(ctx);
  return font;
}

/* Foot's point-size mode uses compositor scale and 96 DPI. Loading the
 * four faces through fcft also preserves its hinting and fallback order. */
TextFont *mt_foot_open(const char *family, double points, double dpi,
                       float *metrics) {
  static gsize initialized;
  if (g_once_init_enter(&initialized)) {
    gboolean ok =
        fcft_init(FCFT_LOG_COLORIZE_NEVER, false, FCFT_LOG_CLASS_ERROR);
    g_once_init_leave(&initialized, ok ? 1 : 2);
  }
  if (initialized != 1)
    return NULL;
  TextFont *font = calloc(1, sizeof(*font));
  if (!font)
    return NULL;
  struct fcft_font_options *opts = fcft_font_options_create();
  if (!opts) {
    free(font);
    return NULL;
  }
  opts->scaling_filter = FCFT_SCALING_FILTER_LANCZOS3;
  opts->color_glyphs.format = PIXMAN_a8r8g8b8;
  opts->color_glyphs.srgb_decode = false;
  char size_str[G_ASCII_DTOSTR_BUF_SIZE], dpi_str[G_ASCII_DTOSTR_BUF_SIZE];
  g_ascii_formatd(size_str, sizeof(size_str), "%.2f", points);
  g_ascii_formatd(dpi_str, sizeof(dpi_str), "%.2f", dpi);
  char *name = g_strdup_printf("%s:size=%s", family, size_str);
  const char *names[] = {name};
  const char *styles[] = {"", ":weight=bold", ":slant=italic",
                          ":weight=bold:slant=italic"};
  for (size_t i = 0; i < 4; i++) {
    char *attrs = g_strdup_printf("dpi=%s%s", dpi_str, styles[i]);
    font->foot_faces[i] = fcft_from_name2(1, names, attrs, opts);
    g_free(attrs);
    if (!font->foot_faces[i]) {
      mt_font_close(font);
      font = NULL;
      break;
    }
  }
  fcft_font_options_destroy(opts);
  g_free(name);
  if (!font)
    return NULL;
  const struct fcft_font *regular = font->foot_faces[0];
  const struct fcft_glyph *m =
      fcft_rasterize_char_utf32(font->foot_faces[0], 'M', FCFT_SUBPIXEL_NONE);
  font->cell_width = MAX(1, m ? m->advance.x : regular->max_advance.x);
  metrics[0] = font->cell_width;
  metrics[1] = MAX(1, MAX(regular->height, regular->ascent + regular->descent));
  metrics[2] = metrics[1] - regular->descent;
  metrics[3] = regular->underline.position;
  metrics[4] = regular->strikeout.position;
  metrics[5] = regular->underline.thickness;
  metrics[6] = regular->ascent;
  metrics[7] = regular->descent;
  metrics[8] = metrics[1] - metrics[6] - metrics[7];
  return font;
}

/* fcft returns borrowed pixman masks or premultiplied color bitmaps. Keep
 * glyph placement relative to the same pen and baseline as Foot. */
static int foot_raster(TextFont *font, const char *text, int len, int style,
                       Raster *out) {
  glong length;
  gunichar *codepoints = g_utf8_to_ucs4_fast(text, len, &length);
  const struct fcft_glyph *single = NULL;
  const struct fcft_glyph **glyphs = &single;
  size_t count = 0;
  int cols = 1;
  struct fcft_font *face = font->foot_faces[style & 3];
  if (length == 1) {
    single = fcft_rasterize_char_utf32(face, codepoints[0], FCFT_SUBPIXEL_NONE);
    count = 1;
  } else if (length > 1) {
    const struct fcft_grapheme *cluster = fcft_rasterize_grapheme_utf32(
        face, length, codepoints, FCFT_SUBPIXEL_NONE);
    if (cluster) {
      glyphs = cluster->glyphs;
      count = cluster->count;
      cols = cluster->cols;
    }
  }
  g_free(codepoints);
  int left = INT_MAX, top = INT_MAX, right = INT_MIN, bottom = INT_MIN;
  int pen = 0;
  for (size_t i = 0; i < count; i++) {
    const struct fcft_glyph *g = glyphs[i];
    if (!g)
      continue;
    int x = pen + g->x - (i && g->x >= 0 && cols == 1 ? font->cell_width : 0);
    if (g->width && g->height) {
      left = MIN(left, x);
      right = MAX(right, x + g->width);
      top = MIN(top, -g->y);
      bottom = MAX(bottom, -g->y + g->height);
    }
    pen += cols > 1 ? font->cell_width : g->advance.x;
  }
  if (right <= left || bottom <= top)
    return 1;
  int width = right - left, height = bottom - top;
  pixman_image_t *image =
      pixman_image_create_bits(PIXMAN_a8r8g8b8, width, height, NULL, 0);
  pixman_color_t white = {0xffff, 0xffff, 0xffff, 0xffff};
  pixman_image_t *ink = pixman_image_create_solid_fill(&white);
  if (!image || !ink) {
    if (image)
      pixman_image_unref(image);
    if (ink)
      pixman_image_unref(ink);
    return 0;
  }
  pen = 0;
  for (size_t i = 0; i < count; i++) {
    const struct fcft_glyph *g = glyphs[i];
    if (!g)
      continue;
    int x = pen + g->x - (i && g->x >= 0 && cols == 1 ? font->cell_width : 0);
    pixman_image_composite32(PIXMAN_OP_OVER, g->is_color_glyph ? g->pix : ink,
                             g->is_color_glyph ? NULL : g->pix, image, 0, 0, 0,
                             0, x - left, -g->y - top, g->width, g->height);
    out->color |= g->is_color_glyph;
    pen += cols > 1 ? font->cell_width : g->advance.x;
  }
  pixman_image_unref(ink);
  out->rgba = calloc((size_t)width * height, 4);
  if (out->rgba) {
    out->x = left;
    out->y = top;
    out->width = width;
    out->height = height;
    int stride = pixman_image_get_stride(image) / 4;
    const uint32_t *pixels = pixman_image_get_data(image);
    for (int y = 0; y < height; y++) {
      for (int x = 0; x < width; x++) {
        uint32_t v = pixels[y * stride + x];
        uint8_t *p = out->rgba + 4 * ((size_t)y * width + x);
        p[0] = v >> 16;
        p[1] = v >> 8;
        p[2] = v;
        p[3] = v >> 24;
      }
    }
  }
  pixman_image_unref(image);
  return out->rgba != NULL;
}

void mt_raster_free(Raster *r) { free(r->rgba); }

int mt_raster(TextFont *font, const char *text, int len, int style, int bucket,
              Raster *out) {
  if (font->foot_faces[0])
    return foot_raster(font, text, len, style, out);
  pango_layout_set_font_description(font->layout, font->faces[style & 3]);
  pango_layout_set_text(font->layout, text, len);
  PangoRectangle ink;
  pango_layout_get_pixel_extents(font->layout, &ink, NULL);
  if (ink.width <= 0 || ink.height <= 0)
    return 1;
  /* Include AA pixels from the subpixel origin and a transparent guard row. */
  out->width = ink.width + 2;
  out->height = ink.height + 2;
  out->x = ink.x - 1;
  out->y =
      ink.y - 1 -
      (int)round((double)pango_layout_get_baseline(font->layout) / PANGO_SCALE);
  cairo_surface_t *surf =
      cairo_image_surface_create(CAIRO_FORMAT_ARGB32, out->width, out->height);
  cairo_t *cr = cairo_create(surf);
  cairo_set_source_rgba(cr, 1, 1, 1, 1);
  cairo_move_to(cr, 1 - ink.x + bucket / 3.0, 1 - ink.y);
  pango_cairo_show_layout(cr, font->layout);
  cairo_surface_flush(surf);
  if (cairo_status(cr) != CAIRO_STATUS_SUCCESS ||
      cairo_surface_status(surf) != CAIRO_STATUS_SUCCESS) {
    cairo_destroy(cr);
    cairo_surface_destroy(surf);
    return 0;
  }
  const uint8_t *pixels = cairo_image_surface_get_data(surf);
  const int stride = cairo_image_surface_get_stride(surf);
  out->rgba = calloc((size_t)out->width * out->height, 4);
  if (!out->rgba) {
    cairo_destroy(cr);
    cairo_surface_destroy(surf);
    return 0;
  }
  for (int y = 0; y < out->height; y++) {
    for (int x = 0; x < out->width; x++) {
      uint32_t v = ((const uint32_t *)(pixels + y * stride))[x];
      unsigned a = v >> 24;
      unsigned r = (v >> 16) & 255, g = (v >> 8) & 255, b = v & 255;
      uint8_t *dst = out->rgba + ((size_t)y * out->width + x) * 4;
      if (a && (r != a || g != a || b != a))
        out->color = 1;
      /* The original colour atlas holds premultiplied sRGB texels. */
      dst[0] = r;
      dst[1] = g;
      dst[2] = b;
      dst[3] = a;
    }
  }
  cairo_destroy(cr);
  cairo_surface_destroy(surf);
  return 1;
}
