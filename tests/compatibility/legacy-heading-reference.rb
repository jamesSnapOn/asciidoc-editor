# Run through the configured asciidoctor-pdf executable with --require, as
# the editor does for reference renderers. No editor or publisher files change.
require 'asciidoctor'
require 'tmpdir'

def assert(value, message)
  raise message unless value
end

def load_reference(source, options = {})
  Asciidoctor.load(source, { safe: :secure, sourcemap: true, header_footer: false }.merge(options))
end

path = File.expand_path('../fixtures/legacy-heading/manual.adoc', __dir__)
fixture = File.binread(path)
source = fixture.gsub("Workshop notes\n==============", "Workshop notes  \n==============  ").gsub("\n", "\r\n")
reference = load_reference(source)
header = reference.header
locations = reference.find_by(context: :section).reject { |node| node.equal?(header) }
assert header.source_location.file.nil?, 'The title must be in the root document.'
assert header.source_location.lineno == 3, 'The map must point to the title, after the comment and ID.'
assert header.title == 'Workshop notes', 'The byline must not become title text.'
assert reference.id == 'workshop', 'The document anchor must remain attached.'
assert reference.author == 'Morgan Example' && reference.attr('email') == 'morgan@example.test', 'The original byline must parse.'
assert reference.attr('revnumber') == '1.1' && reference.attr('revremark') == 'Proof', 'The original revision must parse.'
assert reference.compat_mode, 'A two-line document title enables implicit compatibility mode.'
assert locations.map { |node| [node.title, node.source_location.lineno] } == [['Instruments', 11]],
       'The map must omit heading lookalikes inside listings and block comments.'
['Inside the listing', 'Inside the comment'].each do |lookalike|
  assert Asciidoctor::Parser.is_section_title?(lookalike, '-' * lookalike.length) == 1,
         'Matching underline patterns alone cannot identify an editable heading.'
end

line = header.source_location.lineno - 1
lines = source.lines
title, underline = lines.values_at(line, line + 1).map(&:rstrip)
assert Asciidoctor::Parser.is_section_title?(title).nil?, 'The title alone must not qualify as a heading.'
assert Asciidoctor::Parser.is_section_title?(title, underline) == 0, 'The pair must qualify as a document heading.'
assert Asciidoctor::Parser.is_section_title?(title, '=' * (title.length + 1)) == 0, 'One additional underline character is legal.'
assert Asciidoctor::Parser.is_section_title?(title, '=' * (title.length + 2)).nil?, 'Two additional underline characters are illegal.'

shadow = lines.dup
shadow[line, 2] = ["= #{title}\r\n", "//\r\n"]
modern = load_reference(shadow.join)
assert modern.convert == reference.convert, 'This source map needs an equivalent one-line title shadow.'
assert modern.author == reference.author && modern.attr('revnumber') == reference.attr('revnumber'),
       'Keeping physical line slots must preserve the byline and revision.'
blank_shadow = shadow.dup
blank_shadow[line + 1] = "\r\n"
assert load_reference(blank_shadow.join).author != reference.author, 'A blank shadow slot breaks byline parsing.'

compat = source.sub('Inspect the *pressure gauge*.', 'Inspect the +pressure gauge+.')
compat_modern = load_reference(compat, attributes: ['compat-mode!'])
assert load_reference(compat).convert != compat_modern.convert, 'A compatibility-dependent body must fail equivalence.'

new_title = 'Pump servicing and inspection'
revised_lines = lines.dup
revised_lines[line, 2] = ["#{new_title}  \r\n", "#{'=' * new_title.length}  \r\n"]
revised = load_reference(revised_lines.join)
assert revised.doctitle == new_title && revised.author == reference.author && revised.attr('revnumber') == reference.attr('revnumber'),
       'Retaining the original heading syntax must retain its author and revision metadata.'
assert revised.convert == reference.convert, 'Changing the document title must not change its embedded body.'
assert revised_lines.each_index.reject { |index| revised_lines[index] == lines[index] } == [line, line + 1],
       'Renaming this title should replace only its title and underline lines.'
assert File.binread(path) == fixture, 'The fixture bytes must remain untouched.'

$stdout.puts "PASS legacy title reference (Asciidoctor #{Asciidoctor::VERSION})"
$stdout.flush
exit! 0
