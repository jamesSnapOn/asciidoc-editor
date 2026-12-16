# Run inside the configured Asciidoctor PDF executable. The API handler also
# verifies both drafts with the actual publishing profile before offering a change.
require 'asciidoctor'
require 'json'

def offer_legacy_title_conversion(source, attributes, include_sections = false)
  # The secure parser identifies only the draft's headings. Publishing then
  # resolves any includes and checks the complete output before editing.
  return { status: 'blocked' } if source.include?('{reproducible}')

  options = { safe: :secure, sourcemap: true, header_footer: false, attributes: attributes }
  original = Asciidoctor.load(source, options)
  candidates = include_sections ? original.find_by(context: :section) : [original.header].compact
  lines = source.lines
  destinations = if include_sections
    candidates.filter_map do |heading|
      location = heading.source_location
      next unless location && location.file.nil? && location.lineno.positive? && heading.id
      next if heading.equal?(original.header)

      written = lines[location.lineno - 1]&.chomp
      next unless written && Asciidoctor::Parser.is_section_title?(written.rstrip)

      { line: location.lineno, source: written, id: heading.id }
    end
  else
    []
  end
  edits = candidates.filter_map do |heading|
    location = heading.source_location
    next unless location && location.file.nil? && location.lineno.positive?

    start = location.lineno - 1
    first, second = lines[start, 2].to_a.map(&:chomp)
    next unless first && second
    next if Asciidoctor::Parser.is_section_title?(first.rstrip)

    level = Asciidoctor::Parser.is_section_title?(first.rstrip, second.rstrip)
    document_title = heading.equal?(original.header)
    next unless level && (!document_title || level == 0)

    { line: location.lineno, level: level, title: first, underline: second, document_title: document_title, id: heading.id }
  end.sort_by { |edit| edit.fetch(:line) }
  return { status: 'none', destinations: destinations } if edits.empty?
  return { status: 'blocked', destinations: destinations } unless edits.each_cons(2).all? { |a, b| a.fetch(:line) + 1 < b.fetch(:line) }

  converted = lines.dup
  edits.reverse_each do |edit|
    start = edit.fetch(:line) - 1
    marker = '=' * (edit.fetch(:level) + 1)
    converted[start, 2] = ["#{marker} #{lines[start]}"]
  end
  unless equivalent?(original, Asciidoctor.load(converted.join, options)) &&
      equivalent_branches?(lines, converted, options)
    return { status: 'blocked', destinations: destinations }
  end

  return { status: 'ready', edits: edits, destinations: destinations } if include_sections

  { status: 'ready', **edits.first.slice(:line, :title, :underline) }
end

def equivalent?(before, after)
  header_fields = %w[author authors email revnumber revdate revremark]
  before.doctitle == after.doctitle && before.id == after.id &&
    header_fields.all? { |key| before.attr(key) == after.attr(key) } &&
    section_signature(before) == section_signature(after) && before.convert == after.convert
end

# Recheck the same physical edits with conditional branches enabled and
# disabled. A legacy title can switch compatibility mode elsewhere, including
# inside an inactive branch. Never publish or write these synthetic inputs.
def equivalent_branches?(before, after, options)
  opening = /^(ifdef|ifndef|ifeval)::([^\[]*)\[(.*)\][ 	]*$/
  conditions = {}
  [before, after].each do |lines|
    lines.each do |line|
      next unless (match = opening.match(line.chomp))
      key = match[1] == 'ifeval' ? [:expression, match[3]] : [:names, match[2]]
      conditions[key] ||= conditions.size
    end
  end
  return true if conditions.empty?
  # Bound the parser work for documents with many independent predicates.
  return false if conditions.size > 6
  variant = lambda do |lines, bits|
    lines.map do |line|
      if (match = opening.match(line.chomp))
        expression = match[1] == 'ifeval'
        key = expression ? [:expression, match[3]] : [:names, match[2]]
        on = bits[conditions.fetch(key)] == 1
        on = !on if match[1] == 'ifndef'
        if expression || match[3].empty?
          on ? "ifeval::[1 == 1]\n" : "ifeval::[1 == 0]\n"
        else
          "#{on ? 'ifdef' : 'ifndef'}::asciidoctor[#{match[3]}]\n"
        end
      elsif line.start_with? 'endif::'
        "endif::[]\n"
      else
        line
      end
    end.join
  end
  (0...(1 << conditions.size)).all? do |bits|
    equivalent?(Asciidoctor.load(variant.call(before, bits), options),
                Asciidoctor.load(variant.call(after, bits), options))
  end
end

def section_signature(document)
  document.find_by(context: :section).map do |section|
    [section.level, section.id, section.title, section.sectname, section.style, section.numbered]
  end
end

request = JSON.parse($stdin.read)
$stdout.puts JSON.generate(offer_legacy_title_conversion(request.fetch('source'), request.fetch('attributes'), request['sections']))
$stdout.flush
exit! 0
