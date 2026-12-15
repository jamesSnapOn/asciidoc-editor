require 'asciidoctor-pdf'
require 'json'

# Resolve inheritance, measurements and theme variables with the publishing
# converter. Return formatting data and document fields referenced by running text.
role_key = /\Arole_([A-Za-z0-9-]+)_(background_color|border_color|border_radius|border_width|font_color|font_family|font_size|font_style|text_align|text_decoration|text_decoration_color|text_decoration_width|text_transform)\z/
running_key = /\A(?:header|footer)_(?:recto|verso)(?:_(?:left|center|right))?_content\z/
attribute_reference = /(?<!\\)\{([a-zA-Z_][a-zA-Z0-9_-]*)\}/
generated_fields = Asciidoctor.load('').attributes.keys + %w[
  author authorinitials authors chapter-numeral chapter-title docdate docdatetime
  docdir docfile docname docsubtitle doctitle document-subtitle document-title
  email firstname lastname middlename page-count page-layout page-number
  part-numeral part-title revdate revnumber revremark section-or-chapter-title section-title
  subtitle title
]
catalog = JSON.parse($stdin.read).map do |template|
  begin
    name = template.fetch 'theme'
    directory = template['themesdir']
    theme = Asciidoctor::PDF::ThemeLoader.load_theme name, directory
    roles = theme.to_h.each_with_object({}) do |(key, value), styles|
      next unless (found = role_key.match(key.to_s)) && (value.is_a?(String) || value.is_a?(Numeric))
      next if %w[unresolved subtitle wj].include? found[1]

      (styles[found[1]] ||= {})[found[2]] = value.to_s
    end
    running_fields = theme.to_h.flat_map do |key, value|
      running_key.match?(key.to_s) && value.is_a?(String) ? value.scan(attribute_reference).flatten : []
    end.map(&:downcase).uniq.sort - generated_fields
    { styles: roles.sort.map { |role, formatting| { role: role, formatting: formatting } }, running_fields: running_fields }
  rescue StandardError => error
    warn "Could not read named styles for #{template.fetch('theme')}: #{error.message}"
    diagnostic = error.message.lines.first.to_s.sub(/\A\([^)]*\):\s*/, '').strip
    { styles: [], running_fields: [], diagnostic: diagnostic }
  end
end
puts JSON.generate(catalog)
